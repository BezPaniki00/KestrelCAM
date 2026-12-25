//! Chronological stock collision replay with inner and outer material bounds.
//!
//! A cell centre can prove contact only if it started inside stock and no
//! earlier cutting envelope could have touched it. A cell can prove clearance
//! only if it was outside stock or a cutter pose cleared the entire cell.
//! Unresolved cells are reported separately from contacts.
use super::{
    assembly::{AssemblyPart, AxialAssembly, AxialFrustum, MotionEnvelope},
    rigid_sweep::{tip, Motion, SweepVolume, TipFrame},
    stock_cutter::CutterProfile,
};
use crate::{
    model::StockShape,
    stock_grid::{GridSpec, ValidatedSolid},
    TableTable, ToolShape, WorkpieceModel,
};
use anyhow::{bail, Context, Result};
use nalgebra::{Isometry3, Point3, Vector3};
use parry3d::{bounding_volume::Aabb, shape::TriMesh};
use std::fmt;

const SAMPLE_PITCH_MM: f64 = 0.35;
const MAX_AXIS: f64 = 240.;
const CELL_WORK_BUDGET: usize = 55_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StockMove {
    Rapid,
    Feed,
    Tapping,
}

#[derive(Debug, Clone, Copy)]
pub struct StockContact {
    pub part: AssemblyPart,
    pub location: Point3<f64>,
    pub rapid: bool,
}

impl fmt::Display for StockContact {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rapid {
            write!(
                out,
                "Remaining stock: {} may hit material during rapid",
                self.part
            )
        } else {
            write!(out, "Remaining stock: {} intersects material", self.part)
        }
    }
}

impl std::error::Error for StockContact {}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct StockAudit {
    pub cell_size_mm: Option<f64>,
    pub blocks: usize,
    pub uncertain_blocks: usize,
    pub unavailable: Option<String>,
}

pub struct StockSweep<'a> {
    grid: GridSpec,
    raw: InitialShape<'a>,
    origin: Vector3<f64>,
    cell_radius: f64,
    cells: Vec<Cell>,
    changes: Vec<(usize, Cell)>,
    budget: usize,
    audit: StockAudit,
    last_cut: Option<CutEnd>,
}

enum InitialShape<'a> {
    Box,
    Cylinder {
        center: Point3<f64>,
        radius: f64,
    },
    Mesh {
        mesh: &'a TriMesh,
        solid: ValidatedSolid,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Cell {
    Uninitialized,
    Empty,
    Possible,
    Witness,
}

pub struct StockCheckpoint {
    audit: StockAudit,
    budget: usize,
    last_cut: Option<CutEnd>,
}

#[derive(Clone)]
struct CutEnd {
    pose: [f64; 5],
    cutter: ToolShape,
}

#[derive(Clone, Copy)]
struct Bounds {
    low: Point3<f64>,
    high: Point3<f64>,
}

#[derive(Clone, Copy)]
struct Pose {
    tip: Point3<f64>,
    axis: Vector3<f64>,
}

impl<'a> StockSweep<'a> {
    pub fn from_model(model: &'a WorkpieceModel, origin: Vector3<f64>) -> Result<Self> {
        let aabb = model.stock_aabb();
        let bounds = Bounds {
            low: aabb.mins.cast(),
            high: aabb.maxs.cast(),
        };
        let raw = match &model.stock {
            StockShape::ImportedModel => InitialShape::Mesh {
                mesh: &model.mesh,
                solid: ValidatedSolid::from_mesh(&model.mesh)
                    .context("Cannot classify imported stock")?,
            },
            StockShape::Mesh { mesh } => InitialShape::Mesh {
                mesh: mesh.as_ref(),
                solid: ValidatedSolid::from_mesh(mesh)
                    .context("Cannot classify mesh stock")?,
            },
            StockShape::Cylinder { diameter, .. } => InitialShape::Cylinder {
                center: aabb.center().cast(),
                radius: *diameter * 0.5,
            },
            _ => InitialShape::Box,
        };
        Self::new(bounds, raw, origin)
    }

    pub fn blank_box(min: [f64; 3], max: [f64; 3], origin: Vector3<f64>) -> Result<Self> {
        Self::new(
            Bounds {
                low: Point3::from(min),
                high: Point3::from(max),
            },
            InitialShape::Box,
            origin,
        )
    }

    fn new(bounds: Bounds, raw: InitialShape<'a>, origin: Vector3<f64>) -> Result<Self> {
        let size = bounds.high - bounds.low;
        let pitch = SAMPLE_PITCH_MM.max(size.amax() / MAX_AXIS);
        let resolution: [u32; 3] = size
            .map(|length| (length / pitch).ceil().max(1.) as u32)
            .into();
        let grid = GridSpec::new(bounds.low.into(), bounds.high.into(), resolution)?;
        let spacing = Vector3::from(grid.spacing());
        Ok(Self {
            raw,
            grid,
            origin,
            cell_radius: spacing.norm() * 0.5,
            cells: vec![Cell::Uninitialized; grid.len()],
            changes: Vec::new(),
            budget: CELL_WORK_BUDGET,
            audit: StockAudit {
                cell_size_mm: Some(spacing.amax()),
                ..Default::default()
            },
            last_cut: None,
        })
    }

    pub fn audit(&self) -> &StockAudit {
        &self.audit
    }

    pub fn disable(&mut self, reason: impl Into<String>) {
        self.audit.unavailable.get_or_insert_with(|| reason.into());
    }

    /// Begin an operation. Failed posting must not retain its removed cells.
    pub fn checkpoint(&self) -> StockCheckpoint {
        StockCheckpoint {
            audit: self.audit.clone(),
            budget: self.budget,
            last_cut: self.last_cut.clone(),
        }
    }

    pub fn commit(&mut self) {
        self.changes.clear();
    }

    pub fn rollback(&mut self, checkpoint: StockCheckpoint) {
        for (index, previous) in self.changes.drain(..).rev() {
            self.cells[index] = previous;
        }
        self.audit = checkpoint.audit;
        self.budget = checkpoint.budget;
        self.last_cut = checkpoint.last_cut;
    }

    pub fn trace(
        &mut self,
        table: &TableTable,
        assembly: &AxialAssembly,
        cutter: &ToolShape,
        from: [f64; 5],
        to: [f64; 5],
        frame: TipFrame,
        kind: StockMove,
    ) -> Result<()> {
        if self.audit.unavailable.is_some() {
            return Ok(());
        }
        let next_cut = (kind == StockMove::Feed && frame == TipFrame::Machine).then(|| CutEnd {
            pose: to,
            cutter: cutter.clone(),
        });
        let comes_from_cut = self
            .last_cut
            .take()
            .is_some_and(|cut| cut.pose == from && cut.cutter == *cutter);
        let cutter = match CutterProfile::new(cutter) {
            Ok(cutter) => cutter,
            Err(error) => {
                self.disable(format!("{error:#}"));
                return Ok(());
            }
        };
        let rotary_arc_ambiguous = (from[3] - to[3]).abs().max((from[4] - to[4]).abs()) >= 180.;
        let straight_withdrawal = kind == StockMove::Rapid
            && frame == TipFrame::Machine
            && from[..2] == to[..2]
            && from[3..] == to[3..]
            && to[2] > from[2];
        let uncertain = if straight_withdrawal
            && comes_from_cut
            && cutter.narrows_towards_tip()
            && self.withdrawal_corridor_clear(table, assembly, from, &cutter)
        {
            // Inside stock, every cutter section seen on the return already
            // fit inside the cutter's last cutting pose. The space above
            // that pose and the non-cutting sections were checked separately.
            false
        } else if kind == StockMove::Rapid {
            self.check_rapid(table, assembly, &cutter, from, to, frame)?
        } else if rotary_arc_ambiguous {
            // Removing stock on just one of the possible rotary arcs could
            // produce false material or false clearance on a later move.
            self.disable(
                "Stock replay requires a known rotary arc for cutting blocks of 180° or more",
            );
            true
        } else {
            self.trace_feed(table, assembly, &cutter, from, to, frame, kind)?
        };
        if self.audit.unavailable.is_none() {
            self.audit.blocks += 1;
            self.audit.uncertain_blocks += usize::from(uncertain);
            self.last_cut = next_cut;
        }
        Ok(())
    }

    fn withdrawal_corridor_clear(
        &self,
        table: &TableTable,
        assembly: &AxialAssembly,
        from: [f64; 5],
        cutter: &CutterProfile<'_>,
    ) -> bool {
        let pose = Pose::at(table, from, TipFrame::Machine, self.origin);
        let min = Point3::from(self.grid.min());
        let half = (Point3::from(self.grid.max()) - min) * 0.5;
        let upper_height = (min + half - pose.tip).dot(&pose.axis) + half.dot(&pose.axis.abs());
        let clear_above = |bottom: f64, radius: f64| {
            let top = upper_height + self.roundoff();
            if bottom > top {
                return true;
            }
            let InitialShape::Mesh { mesh, .. } = &self.raw else {
                return false;
            };
            // The column extends beyond the support plane of the entire
            // closed mesh. Any solid in this column must have an exit
            // surface in it. A BVH candidate only means we must fall back
            // to stock replay, never that a collision is certain.
            let bounds = pose.bounds(bottom, top, radius);
            let scale = bounds
                .low
                .coords
                .amax()
                .max(bounds.high.coords.amax())
                .max(radius)
                .max(1.);
            let bounds = bounds.padded(self.roundoff() + scale * 8. * f32::EPSILON as f64);
            let query = Aabb::new(bounds.low.cast(), bounds.high.cast());
            let mut candidates = Vec::new();
            mesh.qbvh().intersect_aabb(&query, &mut candidates);
            candidates.is_empty()
        };
        clear_above(cutter.length, cutter.radius)
            && assembly
                .parts
                .iter()
                .filter(|s| s.part != AssemblyPart::Cutter)
                .all(|s| clear_above(s.bottom_z, s.bottom_radius.max(s.top_radius)))
    }

    fn trace_feed(
        &mut self,
        table: &TableTable,
        assembly: &AxialAssembly,
        cutter: &CutterProfile<'_>,
        from: [f64; 5],
        to: [f64; 5],
        frame: TipFrame,
        kind: StockMove,
    ) -> Result<bool> {
        Motion::new(table, from, to, frame, MotionEnvelope::Linear)?;
        let sections: Vec<_> = assembly
            .parts
            .iter()
            .filter(|s| s.part != AssemblyPart::Cutter)
            .collect();
        let radius = sections
            .iter()
            .map(|s| s.bottom_radius.max(s.top_radius))
            .fold(cutter.radius, f64::max);
        let height = sections
            .iter()
            .map(|s| s.top_z)
            .fold(cutter.length, f64::max);
        let lever = if frame == TipFrame::Machine {
            let pivot = table.config().pivot_offset;
            (tip(from).coords - pivot)
                .norm()
                .max((tip(to).coords - pivot).norm())
        } else {
            0.
        };
        let rotary = ((to[3] - from[3]).abs() + (to[4] - from[4]).abs()).to_radians();
        let distance = (tip(to) - tip(from)).norm() + (radius.hypot(height) + lever) * rotary;
        let origin = self.origin;
        let initial_pose = Pose::at(table, from, frame, origin);
        let final_pose = Pose::at(table, to, frame, origin);
        let pose = |fraction: f64| {
            if rotary == 0. {
                Pose {
                    tip: initial_pose.tip + (final_pose.tip - initial_pose.tip) * fraction,
                    ..initial_pose
                }
            } else {
                let joints = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * fraction);
                Pose::at(table, joints, frame, origin)
            }
        };
        let middle = pose(0.5);
        if self
            .cell_range(middle.bounds(0., height, radius).padded(distance * 0.5))
            .is_none()
        {
            return Ok(false);
        }
        let pitch = self
            .audit
            .cell_size_mm
            .context("Missing stock replay resolution")?;
        let count = (distance / (pitch * 0.8)).ceil().max(1.);
        if count > 100_000. {
            self.disable("Stock sweep exceeds its subdivision budget");
            return Ok(true);
        }
        let count = count as usize;
        let travel = distance / (2. * count as f64) + self.roundoff();
        let certifies_cut = cutter.can_certify_removal && kind != StockMove::Tapping;
        let mut uncertain = !certifies_cut;
        let stock_min = Point3::from(self.grid.min());
        let stock_half = (Point3::from(self.grid.max()) - stock_min) * 0.5;
        let stock_center = stock_min + stock_half;
        for index in 0..count {
            let middle = pose((index as f64 + 0.5) / count as f64);
            let final_pose = pose((index + 1) as f64 / count as f64);
            let cell_radius = self.cell_radius + self.roundoff();
            for section in &sections {
                let radius = section.bottom_radius.max(section.top_radius);
                let bounds = middle
                    .bounds(section.bottom_z, section.top_z, radius)
                    .padded(travel);
                self.visit(bounds, |point, cell| {
                    let (z, r) = middle.axial_coordinates(point);
                    if section_overlaps(
                        section,
                        z - travel - cell_radius,
                        z + travel + cell_radius,
                        r,
                        travel + cell_radius,
                        false,
                    ) {
                        let (end_z, end_r) = final_pose.axial_coordinates(point);
                        let witness = section_overlaps(section, z, z, r, 0., true)
                            || section_overlaps(section, end_z, end_z, end_r, 0., true);
                        if cell == Cell::Witness && witness && !cutter.possible_cut(z, r, travel) {
                            bail!(StockContact {
                                part: section.part,
                                location: point,
                                rapid: false
                            });
                        }
                        uncertain = true;
                    }
                    Ok(cell)
                })?;
            }
            // Only the cutter heights that can reach the original stock
            // affect this interval. In a shallow V-carve the wide upper
            // part of the tool would otherwise dominate the cell queries.
            let central_height = (stock_center - middle.tip).dot(&middle.axis);
            let reach = stock_half.dot(&middle.axis.abs()) + travel;
            let low = (central_height - reach).max(0.);
            let high = (central_height + reach).min(cutter.length);
            if low <= high {
                let radius = cutter.radial_bounds(low, high).1;
                self.visit(
                    middle.bounds(low, high, radius).padded(travel),
                    |point, cell| {
                        let (z, r) = middle.axial_coordinates(point);
                        if certifies_cut
                            && (cutter.contains_ball(z, r, cell_radius) || {
                                let (z, r) = final_pose.axial_coordinates(point);
                                cutter.contains_ball(z, r, cell_radius)
                            })
                        {
                            return Ok(Cell::Empty);
                        }
                        if cell == Cell::Witness && cutter.possible_cut(z, r, travel) {
                            return Ok(Cell::Possible);
                        }
                        Ok(cell)
                    },
                )?;
            }
            if self.audit.unavailable.is_some() {
                break;
            }
        }
        Ok(uncertain)
    }

    fn check_rapid(
        &mut self,
        table: &TableTable,
        assembly: &AxialAssembly,
        cutter: &CutterProfile<'_>,
        from: [f64; 5],
        to: [f64; 5],
        frame: TipFrame,
    ) -> Result<bool> {
        let motion = Motion::new(table, from, to, frame, MotionEnvelope::AxisAlignedBox)?;
        let pivot = table.config().pivot_offset + self.origin;
        let radius = (Point3::from(self.grid.min()) - Point3::from(pivot))
            .abs()
            .sup(&(Point3::from(self.grid.max()) - Point3::from(pivot)).abs())
            .norm();
        let mut budget = 32_768;
        let mut uncertain = false;
        let mut contact = None;
        let result = motion.check(table, radius, &mut budget, |volume| {
            let check = self.rapid_volume(assembly, cutter, volume)?;
            if check.0.is_some() {
                contact = check.0;
            }
            if volume.margin == 0. {
                uncertain |= check.1;
            }
            // Inflated volumes can only establish clearance. Retry narrower
            // angle ranges if their extra clearance margin touches stock.
            Ok((check.0.is_some() || (volume.margin > 0. && check.1)).then_some(()))
        });
        if let Some(hit) = contact {
            bail!(hit);
        }
        // Rotary resolution may be exhausted near stock without proving a
        // centre witness. That remains an unresolved rapid.
        Ok(uncertain || result.is_err())
    }

    fn rapid_volume(
        &mut self,
        assembly: &AxialAssembly,
        cutter: &CutterProfile<'_>,
        volume: &SweepVolume,
    ) -> Result<(Option<StockContact>, bool)> {
        let cell_radius = self.cell_radius + self.roundoff() + volume.margin;
        let cutting_body = AxialFrustum {
            bottom_z: 0.,
            top_z: cutter.length,
            bottom_radius: cutter.radius,
            top_radius: cutter.radius,
            part: AssemblyPart::Cutter,
        };
        let from = volume.from.inf(&volume.to);
        let to = volume.from.sup(&volume.to);
        let inverse = volume.transform.inverse();
        let origin = self.origin;
        let mut hit = None;
        let mut uncertain = false;
        for section in std::iter::once(&cutting_body).chain(
            assembly
                .parts
                .iter()
                .filter(|s| s.part != AssemblyPart::Cutter),
        ) {
            let (low, high) = section.bounds(from, to);
            let bounds = Bounds {
                low: Point3::from(low),
                high: Point3::from(high),
            }
            .padded(volume.margin)
            .transformed(&inverse, origin);
            self.visit(bounds, |point, cell| {
                let machine = volume.transform * (point - origin);
                let x = (from.x - machine.x).max(machine.x - to.x).max(0.);
                let y = (from.y - machine.y).max(machine.y - to.y).max(0.);
                let (low, high, radial) = (machine.z - to.z, machine.z - from.z, x.hypot(y));
                let overlaps = |pad: f64, strict: bool| {
                    if section.part == AssemblyPart::Cutter {
                        let (l, h) = ((low - pad).max(0.), (high + pad).min(cutter.length));
                        l <= h
                            && (!strict || (h > 0. && l < cutter.length))
                            && if strict {
                                radial < cutter.radial_bounds(l, h).1
                            } else {
                                radial <= cutter.radial_bounds(l, h).1 + pad
                            }
                    } else {
                        section_overlaps(section, low - pad, high + pad, radial, pad, strict)
                    }
                };
                if overlaps(cell_radius, false) {
                    uncertain = true;
                    if cell == Cell::Witness && volume.margin == 0. && overlaps(0., true) {
                        hit.get_or_insert(StockContact {
                            part: section.part,
                            location: point,
                            rapid: true,
                        });
                    }
                }
                Ok(cell)
            })?;
            if hit.is_some() {
                break;
            }
        }
        Ok((hit, uncertain))
    }

    fn roundoff(&self) -> f64 {
        self.grid
            .min()
            .into_iter()
            .chain(self.grid.max())
            .map(f64::abs)
            .fold(1., f64::max)
            * f64::EPSILON
            * 4096.
            + 1e-8
    }

    fn cell_range(&self, bounds: Bounds) -> Option<([u32; 3], [u32; 3])> {
        let min = self.grid.min();
        let max = self.grid.max();
        if (0..3).any(|axis| bounds.low[axis] > max[axis] || bounds.high[axis] < min[axis]) {
            return None;
        }
        let resolution = self.grid.resolution();
        let step = self.grid.spacing();
        let index = |point: Point3<f64>| {
            std::array::from_fn(|axis| {
                ((point[axis] - min[axis]) / step[axis])
                    .floor()
                    .clamp(0., f64::from(resolution[axis] - 1)) as u32
            })
        };
        Some((index(bounds.low), index(bounds.high)))
    }

    fn visit(
        &mut self,
        bounds: Bounds,
        mut examine: impl FnMut(Point3<f64>, Cell) -> Result<Cell>,
    ) -> Result<()> {
        if self.audit.unavailable.is_some() {
            return Ok(());
        }
        let Some((min, max)) = self.cell_range(bounds.padded(self.roundoff())) else {
            return Ok(());
        };
        let count = (0..3)
            .map(|axis| (max[axis] - min[axis] + 1) as usize)
            .product();
        let Some(remaining) = self.budget.checked_sub(count) else {
            self.disable("Stock replay exceeded its cell-query budget");
            return Ok(());
        };
        self.budget = remaining;
        let base = self.grid.min();
        let step = self.grid.spacing();
        let [nx, ny, _] = self.grid.resolution().map(|size| size as usize);
        for z in min[2]..=max[2] {
            for y in min[1]..=max[1] {
                for x in min[0]..=max[0] {
                    let index = (z as usize * ny + y as usize) * nx + x as usize;
                    if self.cells[index] == Cell::Empty {
                        continue;
                    }
                    let point = Point3::from(std::array::from_fn::<_, 3, _>(|axis| {
                        base[axis] + (f64::from([x, y, z][axis]) + 0.5) * step[axis]
                    }));
                    if self.cells[index] == Cell::Uninitialized {
                        self.cells[index] = self.raw.classify(point, self.cell_radius)?;
                    }
                    let previous = self.cells[index];
                    if previous != Cell::Empty {
                        let next = examine(point, previous)?;
                        if previous != next {
                            self.changes.push((index, previous));
                            self.cells[index] = next;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl InitialShape<'_> {
    fn classify(&self, point: Point3<f64>, cell_radius: f64) -> Result<Cell> {
        match self {
            Self::Box => Ok(Cell::Witness),
            Self::Cylinder { center, radius } => {
                let radial = (point.x - center.x).hypot(point.y - center.y);
                if radial < *radius {
                    Ok(Cell::Witness)
                } else if radial <= radius + cell_radius {
                    Ok(Cell::Possible)
                } else {
                    Ok(Cell::Empty)
                }
            }
            Self::Mesh { mesh, solid } => {
                if solid.contains(point.into())? {
                    return Ok(Cell::Witness);
                }
                let delta = Vector3::repeat(cell_radius + 1e-8);
                let bounds = Aabb::new((point - delta).cast(), (point + delta).cast());
                let mut triangles = Vec::new();
                mesh.qbvh().intersect_aabb(&bounds, &mut triangles);
                Ok(if triangles.is_empty() {
                    Cell::Empty
                } else {
                    Cell::Possible
                })
            }
        }
    }
}

impl Bounds {
    fn padded(self, distance: f64) -> Self {
        let margin = Vector3::repeat(distance);
        Self {
            low: self.low - margin,
            high: self.high + margin,
        }
    }

    fn transformed(self, transform: &Isometry3<f64>, origin: Vector3<f64>) -> Self {
        let half = (self.high - self.low) * 0.5;
        let center = transform * (self.low + half) + origin;
        let half = transform.rotation.to_rotation_matrix().matrix().abs() * half;
        Self {
            low: center - half,
            high: center + half,
        }
    }
}

impl Pose {
    fn at(table: &TableTable, joints: [f64; 5], frame: TipFrame, origin: Vector3<f64>) -> Self {
        let transform = table.workpiece_to_machine(joints[3], joints[4]).inverse();
        let point = match frame {
            TipFrame::Machine => transform * tip(joints),
            TipFrame::WorkpieceTcp => tip(joints),
        };
        Self {
            tip: point + origin,
            axis: transform.rotation * Vector3::z(),
        }
    }

    fn bounds(self, bottom: f64, top: f64, radius: f64) -> Bounds {
        let a = self.tip + self.axis * bottom;
        let b = self.tip + self.axis * top;
        let radial = self
            .axis
            .map(|axis| (1. - axis * axis).max(0.).sqrt() * radius);
        Bounds {
            low: a.inf(&b) - radial,
            high: a.sup(&b) + radial,
        }
    }

    fn axial_coordinates(self, point: Point3<f64>) -> (f64, f64) {
        let offset = point - self.tip;
        let z = offset.dot(&self.axis);
        (z, (offset - self.axis * z).norm())
    }
}

fn section_overlaps(
    section: &AxialFrustum,
    low: f64,
    high: f64,
    radial: f64,
    pad: f64,
    strict: bool,
) -> bool {
    let (l, h) = (low.max(section.bottom_z), high.min(section.top_z));
    if l > h || (strict && (h <= section.bottom_z || l >= section.top_z)) {
        return false;
    }
    let length = section.top_z - section.bottom_z;
    let maximum = if length > 0. {
        let radius = |z: f64| {
            section.bottom_radius
                + (z - section.bottom_z) / length * (section.top_radius - section.bottom_radius)
        };
        radius(l).max(radius(h))
    } else {
        section.bottom_radius.max(section.top_radius)
    };
    if strict {
        radial < maximum
    } else {
        radial <= maximum + pad
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{kinematics::default_trunnion_config, Tool};

    fn setup() -> (TableTable, StockSweep<'static>) {
        let mut machine = default_trunnion_config();
        machine.pivot_offset = Vector3::zeros();
        let table = TableTable::new(machine).unwrap();
        let stock =
            StockSweep::blank_box([-8., -8., -24.], [8., 8., 0.], Vector3::zeros()).unwrap();
        (table, stock)
    }

    fn drill(diameter: f64, flute_length: f64) -> Tool {
        let mut tool = Tool::flat_end(1, "Drill", diameter, flute_length);
        tool.shape = ToolShape::Drill {
            diameter,
            flute_length,
            point_angle: 118.,
        };
        tool.shank_diameter = diameter.max(6.);
        tool
    }

    fn plunge(
        table: &TableTable,
        stock: &mut StockSweep<'_>,
        tool: &Tool,
        bottom: f64,
    ) -> Result<()> {
        let assembly = AxialAssembly::for_part(tool).unwrap();
        stock.trace(
            table,
            &assembly,
            &tool.shape,
            [0., 0., 2., 0., 0.],
            [0., 0., bottom, 0., 0.],
            TipFrame::Machine,
            StockMove::Feed,
        )
    }

    #[test]
    fn stock_replay_checks_material_left_before_the_shank_arrives() {
        let (table, mut stock) = setup();
        let tool = drill(3., 12.);
        let error = plunge(&table, &mut stock, &tool, -16.).unwrap_err();
        let hit = error
            .downcast_ref::<StockContact>()
            .expect("a material witness");
        assert_eq!(hit.part, AssemblyPart::Shank);
        assert!(!hit.rapid);
        assert!(hit.location.x.hypot(hit.location.y) > 1.5 && hit.location.z < 0.);

        let (table, mut stock) = setup();
        plunge(&table, &mut stock, &drill(8., 20.), -7.).unwrap();
        stock.commit();
        plunge(&table, &mut stock, &tool, -16.).unwrap();
        assert_eq!(stock.audit().blocks, 2);
        assert!(stock.audit().unavailable.is_none());
    }

    #[test]
    fn rollback_restores_stock_removed_by_a_failed_operation() {
        let (table, mut stock) = setup();
        let checkpoint = stock.checkpoint();
        plunge(&table, &mut stock, &drill(8., 20.), -7.).unwrap();
        stock.rollback(checkpoint);
        assert_eq!(stock.audit().blocks, 0);
        let error = plunge(&table, &mut stock, &drill(3., 12.), -16.).unwrap_err();
        assert!(error.downcast_ref::<StockContact>().is_some());
    }

    #[test]
    fn rapid_does_not_remove_material_and_can_hit_the_cutting_edge() {
        let (table, mut stock) = setup();
        let tool = drill(3., 12.);
        let geometry = AxialAssembly::for_part(&tool).unwrap();
        let error = stock
            .trace(
                &table,
                &geometry,
                &tool.shape,
                [-7., -7., 2., 0., 0.],
                [7., 7., -2., 0., 0.],
                TipFrame::Machine,
                StockMove::Rapid,
            )
            .unwrap_err();
        let hit = error.downcast_ref::<StockContact>().unwrap();
        assert!(hit.rapid);
        assert_eq!(hit.part, AssemblyPart::Cutter);
        assert!(stock.changes.is_empty());
    }

    #[test]
    fn drill_point_does_not_clear_a_full_diameter_at_the_hole_bottom() {
        let (table, mut stock) = setup();
        let tool = drill(8., 20.);
        plunge(&table, &mut stock, &tool, -7.).unwrap();
        let mut cutter_witness_near_bottom = false;
        let center = Point3::new(2., 0., -6.9);
        stock
            .visit(
                Bounds {
                    low: center,
                    high: center,
                },
                |_point, cell| {
                    cutter_witness_near_bottom |= cell == Cell::Witness;
                    Ok(cell)
                },
            )
            .unwrap();
        assert!(cutter_witness_near_bottom);
    }

    #[test]
    fn a_tall_neighbour_only_blocks_withdrawal_inside_the_swept_column() {
        let (table, _) = setup();
        let tool = drill(4., 10.);
        let assembly = AxialAssembly::for_part(&tool).unwrap();
        let cutter = CutterProfile::new(&tool.shape).unwrap();
        let mut points = Vec::new();
        let mut faces = Vec::new();
        for (x0, x1, z) in [(-8., 8., 5.), (9., 12., 20.)] {
            let offset = points.len() as u32;
            for h in [0., z] {
                for (x, y) in [(x0, -5.), (x1, -5.), (x1, 5.), (x0, 5.)] {
                    points.push(Point3::new(x, y, h));
                }
            }
            for [a, b, c, d] in [
                [0, 3, 2, 1],
                [4, 5, 6, 7],
                [0, 1, 5, 4],
                [1, 2, 6, 5],
                [2, 3, 7, 6],
                [3, 0, 4, 7],
            ] {
                faces.push([a, b, c].map(|i| i + offset));
                faces.push([a, c, d].map(|i| i + offset));
            }
        }
        let model = WorkpieceModel::new(TriMesh::new(points, faces), StockShape::ImportedModel);
        let stock = StockSweep::from_model(&model, Vector3::new(1., 0., 0.)).unwrap();
        let clear =
            |x| stock.withdrawal_corridor_clear(&table, &assembly, [x, 0., 4., 0., 0.], &cutter);
        assert!(clear(4.5));
        assert!(!clear(5.)); // shank tangent, cutter still clears
        assert!(!clear(5.5));
        assert!(!clear(8.5));
    }

    #[test]
    fn a_straight_withdrawal_can_clear_without_eroding_hole_boundaries() {
        let (table, mut stock) = setup();
        let tool = drill(3., 12.);
        plunge(&table, &mut stock, &tool, -5.).unwrap();
        let geometry = AxialAssembly::for_part(&tool).unwrap();
        stock
            .trace(
                &table,
                &geometry,
                &tool.shape,
                [0., 0., -5., 0., 0.],
                [0., 0., 2., 0., 0.],
                TipFrame::Machine,
                StockMove::Rapid,
            )
            .unwrap();
        assert_eq!(stock.audit().uncertain_blocks, 0);

        plunge(&table, &mut stock, &tool, -5.).unwrap();
        let error = stock
            .trace(
                &table,
                &geometry,
                &tool.shape,
                [0., 0., -5., 0., 0.],
                [7., 0., -5., 0., 0.],
                TipFrame::Machine,
                StockMove::Rapid,
            )
            .unwrap_err();
        assert!(error.downcast_ref::<StockContact>().is_some());
    }

    #[test]
    fn stock_sweep_supports_arbitrary_mesh_stock() {
        let part_pts = vec![
            Point3::new(0.0f32, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(2.0, 4.0, 0.0),
        ];
        let part_tris = vec![[0u32, 1, 2]];
        // Stock block [-6..6, -6..6, -20..0] — deep enough for shank contact at -16
        let stock_pts = vec![
            Point3::new(-6.0f32, -6.0, -20.0),
            Point3::new(6.0, -6.0, -20.0),
            Point3::new(6.0, 6.0, -20.0),
            Point3::new(-6.0, 6.0, -20.0),
            Point3::new(-6.0, -6.0, 0.0),
            Point3::new(6.0, -6.0, 0.0),
            Point3::new(6.0, 6.0, 0.0),
            Point3::new(-6.0, 6.0, 0.0),
        ];
        let stock_tris = vec![
            [0u32, 3, 2],
            [0, 2, 1],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        let stock_mesh = std::sync::Arc::new(TriMesh::new(stock_pts, stock_tris));
        let model = WorkpieceModel::new(
            TriMesh::new(part_pts, part_tris),
            StockShape::Mesh { mesh: stock_mesh },
        );
        let mut machine = default_trunnion_config();
        machine.pivot_offset = Vector3::zeros();
        let table = TableTable::new(machine).unwrap();
        let mut sweep = StockSweep::from_model(&model, Vector3::zeros()).unwrap();
        let tool = drill(3., 12.);
        let err = plunge(&table, &mut sweep, &tool, -16.).unwrap_err();
        let hit = err.downcast_ref::<StockContact>().expect("StockContact");
        assert_eq!(hit.part, AssemblyPart::Shank);
    }
}
