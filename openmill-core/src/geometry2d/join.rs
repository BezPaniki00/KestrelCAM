use super::{distance, Affine2, Curve2, Path2, Point2};
use anyhow::{ensure, Result};
use std::collections::BTreeMap;

/// Join only uniquely matching endpoints. Tiny gaps are explicit line bridges;
/// T-junctions and ambiguous near-neighbors fail without partially editing data.
pub fn join_paths(paths: &[Path2], tolerance_mm: f64) -> Result<Vec<Path2>> {
    ensure!(
        tolerance_mm.is_finite() && tolerance_mm > 0.,
        "Join tolerance must be positive"
    );
    ensure!(paths.len() <= 10000, "Join exceeds 10000 input paths");
    let mut output = paths
        .iter()
        .filter(|p| p.closed)
        .cloned()
        .collect::<Vec<_>>();
    let open = paths.iter().filter(|p| !p.closed).collect::<Vec<_>>();
    #[derive(Default)]
    struct Node {
        edges: Vec<(usize, usize)>,
    }
    let mut nodes: Vec<Node> = Vec::new();
    let mut buckets: BTreeMap<(i64, i64), Vec<(Point2, usize)>> = BTreeMap::new();
    let mut ends = Vec::new();
    let origin = open.first().map_or([0.; 2], |p| p.start);
    for (index, path) in open.iter().enumerate() {
        path.flatten(tolerance_mm, Affine2::default())?;
        let mut endpoints = [0; 2];
        for (side, point) in [path.start, path.end()].into_iter().enumerate() {
            let cell = [
                ((point[0] - origin[0]) / tolerance_mm).floor(),
                ((point[1] - origin[1]) / tolerance_mm).floor(),
            ];
            ensure!(
                cell.iter().all(|v| v.is_finite() && v.abs() < 9e15),
                "Join coordinates exceed precision budget"
            );
            let cell = (cell[0] as i64, cell[1] as i64);
            let mut candidates = Vec::new();
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(bucket) = buckets.get(&(cell.0 + dx, cell.1 + dy)) {
                        candidates.extend(
                            bucket
                                .iter()
                                .filter(|(other, _)| distance(*other, point) <= tolerance_mm)
                                .map(|&(_, index)| index),
                        );
                    }
                }
            }
            ensure!(
                candidates.len() <= 1,
                "Ambiguous vector endpoints within join tolerance"
            );
            let node = if let Some(index) = candidates.first() {
                *index
            } else {
                let index = nodes.len();
                nodes.push(Node::default());
                index
            };
            // Index both ends of a match. A third endpoint can be near the
            // second one only, including across a bucket boundary.
            buckets.entry(cell).or_default().push((point, node));
            nodes[node].edges.push((index, side));
            ensure!(
                nodes[node].edges.len() <= 2,
                "Vector junction has more than two incident paths"
            );
            endpoints[side] = node;
        }
        ends.push(endpoints);
    }
    let mut visited = vec![false; open.len()];
    // Visit open chains from their tips, then the remaining cycles. Scanning
    // all nodes for every disconnected path made sparse imports quadratic.
    let tips = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| (n.edges.len() == 1).then_some(i));
    for start in tips.chain(ends.iter().map(|e| e[0])) {
        if nodes[start].edges.iter().all(|&(i, _)| visited[i]) {
            continue;
        }
        let mut node = start;
        let mut path: Option<Path2> = None;
        loop {
            let Some((index, side)) = nodes[node].edges.iter().copied().find(|e| !visited[e.0])
            else {
                break;
            };
            let next = if side == 0 {
                open[index].clone()
            } else {
                open[index].reversed()
            };
            if let Some(path) = &mut path {
                if distance(path.end(), next.start) > 1e-12 {
                    path.segments.push(Curve2::Line { end: next.start });
                }
                path.segments.extend(next.segments);
            } else {
                path = Some(next);
            }
            visited[index] = true;
            node = ends[index][1 - side];
            if node == start {
                path.as_mut().unwrap().closed = true;
                break;
            }
        }
        let mut path = path.expect("Unvisited vector graph edge");
        if path.closed
            && matches!(path.segments.last(),Some(Curve2::Line {end}) if distance(*end,path.start)<1e-12)
        {
            path.segments.pop();
        }
        path.flatten(tolerance_mm, Affine2::default())?;
        output.push(path);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn four_unordered_lines_close_without_joining_a_distant_component() {
        let line = |a, b| Path2::polyline(vec![a, b], false).unwrap();
        let paths = vec![
            line([2., 2.], [2., 0.]),
            line([0., 0.], [2., 0.]),
            line([0., 2.], [2., 2.]),
            line([0., 0.], [0., 2.]),
            line([10., 0.], [12., 0.]),
        ];
        let joined = join_paths(&paths, 0.001).unwrap();
        assert_eq!(joined.len(), 2);
        assert_eq!(joined.iter().filter(|p| p.closed).count(), 1);
        let ring = joined
            .iter()
            .find(|p| p.closed)
            .unwrap()
            .flatten(0.001, Affine2::default())
            .unwrap();
        assert_eq!(
            super::super::Region2::new(vec![ring], 0.001)
                .unwrap()
                .area(),
            4.
        );
    }
    #[test]
    fn reversed_curves_preserve_bezier_controls_and_arc_sweep() {
        let p = Path2 {
            start: [0., 0.],
            segments: vec![
                Curve2::Cubic {
                    control1: [1., 2.],
                    control2: [3., 4.],
                    end: [4., 0.],
                },
                Curve2::Arc {
                    center: [4., 2.],
                    radii: [2., 2.],
                    rotation: 0.,
                    start: -std::f64::consts::FRAC_PI_2,
                    sweep: std::f64::consts::PI,
                },
            ],
            closed: false,
        };
        let reverse = p.reversed();
        assert!(matches!(reverse.segments[0],Curve2::Arc {sweep,..} if sweep<0.));
        let a = p.flatten(0.001, Affine2::default()).unwrap();
        let mut b = reverse.flatten(0.001, Affine2::default()).unwrap();
        b.reverse();
        assert_eq!(a.len(), b.len());
        for (a, b) in a.into_iter().zip(b) {
            assert!(distance(a, b) < 1e-9);
        }
    }
    #[test]
    fn ambiguous_chain_of_nearby_ends_is_rejected_in_any_input_order() {
        // A-B and B-C are in range, but A-C are not. Joining either pair
        // would silently discard the other valid match for B.
        let line = |x, y| Path2::polyline(vec![[x, 0.], [y, 10.]], false).unwrap();
        let lines = [line(0., -5.), line(0.075, 0.), line(0.15, 5.)];
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let paths = order.map(|i| lines[i].clone());
            assert!(join_paths(&paths, 0.1).is_err(), "order {order:?}");
        }
    }

    #[test]
    fn ambiguous_junction_is_rejected_instead_of_guessing_a_bridge() {
        let line = |a, b| Path2::polyline(vec![a, b], false).unwrap();
        let paths = vec![
            line([0., 0.], [1., 0.]),
            line([1., 0.], [2., 0.]),
            line([1., 0.], [1., 1.]),
        ];
        assert!(join_paths(&paths, 0.001).is_err());
    }
}
