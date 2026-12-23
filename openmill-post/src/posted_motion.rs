//! Modal motion emitted by OpenMill's built-in posts.
use anyhow::{ensure, Result};
use nalgebra::Point3;
use openmill_core::TableTable;

pub(crate) struct Block {
    pub ij: [Option<f64>; 2],
    pub motion: Option<Motion>,
    pub words: [Option<f64>; 5],
    pub feed: Option<f64>,
    pub dwell: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Motion {
    Arc(bool), // true for clockwise
    Rapid,
    Feed,
    Dwell,
    Tapping,
}

#[derive(Clone, Copy)]
pub(crate) struct Position {
    axes: [Option<f64>; 5],
    pub inverse_time: bool,
    pub tcp: bool,
}

impl Position {
    pub fn unknown(rotary: bool) -> Self {
        let flat = (!rotary).then_some(0.);
        Self {
            axes: [None, None, None, flat, flat],
            inverse_time: false,
            tcp: false,
        }
    }

    pub fn move_to(
        &mut self,
        table: &TableTable,
        words: [Option<f64>; 5],
        scale: f64,
    ) -> Result<()> {
        ensure!(
            words.iter().flatten().all(|v| v.is_finite()),
            "Posted motion has a non-finite axis"
        );
        self.update_rotaries(words);
        if self.tcp {
            // Fanuc's generated TCP blocks fully specify the tip in the
            // workpiece frame. Store the equivalent joint position for the
            // next block, including a possible switch back to G43.
            let [Some(x), Some(y), Some(z), Some(a), Some(c)] = words else {
                anyhow::bail!("Posted TCP motion has incomplete axes");
            };
            let point = Point3::new(x / scale, y / scale, z / scale);
            let xyz = table.linear_axes(&point, a, c);
            self.axes[..3].copy_from_slice(&xyz.map(Some));
        } else {
            for (axis, word) in self.axes[..3].iter_mut().zip(words[..3].iter()) {
                if let Some(value) = word {
                    *axis = Some(value / scale);
                }
            }
        }
        Ok(())
    }
    pub fn complete(&self) -> Option<[f64; 5]> {
        let [x, y, z, a, c] = self.axes;
        Some([x?, y?, z?, a?, c?])
    }

    pub fn linear_axes(&self) -> [Option<f64>; 3] {
        [self.axes[0], self.axes[1], self.axes[2]]
    }

    pub fn rotary_angles(&self) -> Option<[f64; 2]> {
        Some([self.axes[3]?, self.axes[4]?])
    }

    fn update_rotaries(&mut self, words: [Option<f64>; 5]) {
        for i in [3, 4] {
            if let Some(angle) = words[i] {
                self.axes[i] = Some(angle);
            }
        }
    }

    pub fn read(&mut self, line: &str) -> Block {
        let mut motion = None;
        let mut words = [None; 5];
        let mut feed = None;
        let mut dwell = None;
        let mut ij = [None; 2];
        for word in line
            .split('(')
            .next()
            .unwrap_or("")
            .split_ascii_whitespace()
        {
            match word {
                "G93" => self.inverse_time = true,
                "G94" => self.inverse_time = false,
                "G43.4" => self.tcp = true,
                "G43" | "G49" => self.tcp = false,
                "G0" => motion = Some(Motion::Rapid),
                "G1" => motion = Some(Motion::Feed),
                "G2" | "G02" => motion = Some(Motion::Arc(true)),
                "G3" | "G03" => motion = Some(Motion::Arc(false)),
                "G4" => motion = Some(Motion::Dwell),
                "G33.1" | "G74" | "G84" | "G84.2" | "G84.3" => motion = Some(Motion::Tapping),
                _ => match word.as_bytes()[0] {
                    b'X' => words[0] = word[1..].parse().ok(),
                    b'I' => ij[0] = word[1..].parse().ok(),
                    b'J' => ij[1] = word[1..].parse().ok(),
                    b'Y' => words[1] = word[1..].parse().ok(),
                    b'Z' => words[2] = word[1..].parse().ok(),
                    b'A' => words[3] = word[1..].parse().ok(),
                    b'C' => words[4] = word[1..].parse().ok(),
                    b'F' => feed = word[1..].parse().ok(),
                    b'P' => dwell = word[1..].parse().ok(),
                    _ => {}
                },
            }
        }
        Block {
            ij,
            motion,
            words,
            feed,
            dwell,
        }
    }
}

/// Recover the actual, rounded +Z milling coordinates from an operation
/// produced by a built-in post. Reject missing, reordered or unmapped
/// motion. Controller tool changes and reference returns are not cuts.
pub fn posted_vertical_paths(
    lines: &[crate::ProgramLine],
    source: &[openmill_core::Toolpath],
    units: openmill_core::Units,
    origin: nalgebra::Vector3<f64>,
) -> Result<Vec<openmill_core::Toolpath>> {
    let mut paths = source.to_vec();
    let mut expected = source
        .iter()
        .enumerate()
        .flat_map(|(i, path)| path.points.iter().enumerate().map(move |(j, p)| (i, j, p)));
    let mut position = Position::unknown(false);
    let scale = crate::validation::units_scale(units);
    for (block, site) in lines {
        for line in block.lines() {
            let Block { motion, words, .. } = position.read(line);
            let Some(motion) = motion else {
                let reference_return = line
                    .split('(')
                    .next()
                    .unwrap_or("")
                    .split_ascii_whitespace()
                    .any(|w| w == "G28");
                ensure!(
                    words.iter().all(Option::is_none)
                        || (reference_return && words == [None, None, Some(0.), None, None]),
                    "Unmapped positioning command during residual check: {line}"
                );
                continue;
            };
            let Some((i, j, p)) = expected.next() else {
                anyhow::bail!("Extra motion in posted paths")
            };
            ensure!(
                site.is_some_and(|s| s.path_index == i && s.point_index == j),
                "Missing or reordered posted point on path {}",
                i + 1
            );
            ensure!(
                !position.tcp
                    && !position.inverse_time
                    && p.orientation.as_ref() == &nalgebra::Vector3::z(),
                "Rest machining requires fixed +Z and feed per minute"
            );
            if matches!(p.move_type, openmill_core::MoveType::Dwell { .. }) {
                ensure!(
                    motion == Motion::Dwell && words.iter().all(Option::is_none) && j > 0,
                    "Unexpected dwell in posted paths"
                );
                paths[i].points[j].position = paths[i].points[j - 1].position;
                continue;
            }
            ensure!(
                motion
                    == if p.move_type.is_cutting() {
                        Motion::Feed
                    } else {
                        Motion::Rapid
                    },
                "Posted motion type changed on path {}",
                i + 1
            );
            let [Some(x), Some(y), Some(z), a, c] = words else {
                anyhow::bail!("Incomplete posted XYZ: {line}")
            };
            ensure!(
                a.unwrap_or(0.) == 0. && c.unwrap_or(0.) == 0.,
                "Unexpected rotary motion: {line}"
            );
            let xyz = Point3::new(x / scale, y / scale, z / scale) + origin;
            ensure!(
                xyz.coords.iter().all(|v| v.is_finite()),
                "Invalid posted XYZ"
            );
            paths[i].points[j].position = xyz;
        }
    }
    ensure!(
        expected.next().is_none(),
        "Missing motion at end of posted paths"
    );
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProgramPoint;
    use nalgebra::Vector3;
    use openmill_core::{MoveType, OperationType, Toolpath, ToolpathPoint, Units};

    #[test]
    fn rounded_xyz_returns_to_project_space_and_rejects_bad_motion() {
        let mut path = Toolpath::new(1, OperationType::Contour, "test");
        let mut cut = ToolpathPoint::rapid(Point3::new(5., 8., -3.1));
        cut.move_type = MoveType::Linear;
        cut.feed_rate = 123.;
        path.points.push(cut);
        let origin = Vector3::new(10., -4., 1.);
        let point = Some(ProgramPoint {
            path_index: 0,
            point_index: 0,
        });
        let read = |s: &str, index| {
            posted_vertical_paths(
                &[(s.into(), index)],
                std::slice::from_ref(&path),
                Units::Imperial,
                origin,
            )
        };
        let result = read("N30 G1 X-0.200 Y0.500 Z-0.125 A0 C0 F5", point).unwrap();
        assert!((result[0].points[0].position - Point3::new(4.92, 8.7, -2.175)).norm() < 1e-10);
        assert!(read("G1 X1 Y2 Z3", None).is_err());
        assert!(read(
            "G1 X1 Y2 Z3",
            Some(ProgramPoint {
                path_index: 1,
                point_index: 0
            })
        )
        .is_err());
        for bad in [
            "G1 X1 Z3",
            "G1 X1 Y2 Z3 A1",
            "G0 X1 Y2 Z3",
            "G1 X1 Y2 Z3\nG1 X2 Y2 Z3",
            "(empty)",
        ] {
            assert!(read(bad, point).is_err(), "{bad}");
        }
    }
}

/// Modal A/C values at the posted points of a preview. The returned samples
/// follow the generated point index, including lines with positioning words
/// that carry no source index.
pub fn rotary_angles_by_point(
    lines: &[(String, Option<usize>)],
    point_count: usize,
) -> Vec<[f64; 2]> {
    let mut result = vec![[0.; 2]; point_count];
    let mut position = Position::unknown(false);
    for (block, source) in lines {
        for line in block.lines() {
            let Block { motion, words, .. } = position.read(line);
            if matches!(motion, Some(Motion::Feed | Motion::Rapid)) {
                position.update_rotaries(words);
            }
        }
        if let Some(destination) = source.and_then(|index| result.get_mut(index)) {
            *destination = position.rotary_angles().unwrap_or([0.; 2]);
        }
    }
    result
}
