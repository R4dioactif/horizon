//! `Shapes.faceShapeOccludes` for every pair of face shapes that can meet, on bits: joining the shapes pair by
//! pair takes hours once a mod brings thousands of them.
use super::{EMPTY, FULL};
use horizon_core::geometry::{Aabb, VoxelShape};

/// The least difference between two coordinates of a joined shape (`Shapes.EPSILON`).
const EPSILON: f64 = 1.0e-7;

/// Coordinates of every edge of `faces` across the square, ascending, without near duplicates.
fn edges<'a>(boxes: impl Iterator<Item = &'a Aabb>, axis: usize) -> Vec<f64> {
    let mut edges = vec![0.0, 1.0];
    for b in boxes {
        for p in [b.min_position(), b.max_position()] {
            edges.push(p.components()[axis].clamp(0.0, 1.0));
        }
    }
    edges.sort_unstable_by(f64::total_cmp);
    edges.dedup_by(|next, kept| *next - *kept < EPSILON);
    edges
}

/// `occludes[a * n + b]` for every two of the `n` `shapes` that can meet, given each cell's faces by direction. A face
/// only ever meets one that crosses the same axis (Down and Up, North and South, West and East); the rest stay false.
pub(super) fn table(
    shapes: &[VoxelShape],
    cells: impl Iterator<Item = [u16; 6]> + Clone,
) -> Vec<bool> {
    let n = shapes.len();
    let mut occludes = vec![false; n * n];
    for (pair, axis) in [1, 2, 0].into_iter().enumerate() {
        let faces = cells.clone().flat_map(|c| [c[2 * pair], c[2 * pair + 1]]);
        let mut ids: Vec<u16> = faces.filter(|&face| face != FULL).collect();
        ids.push(EMPTY);
        ids.sort_unstable();
        ids.dedup();
        cover(shapes, &ids, axis, &mut occludes);
    }
    // A full face covers any other.
    for other in 0..n {
        occludes[FULL as usize * n + other] = true;
        occludes[other * n + FULL as usize] = true;
    }
    occludes
}

/// Fill `occludes[a * n + b]` for every two of `ids`, the faces that cross `axis` (they fill the block along it):
/// true when the two together cover the whole square.
fn cover(shapes: &[VoxelShape], ids: &[u16], axis: usize, occludes: &mut [bool]) {
    let across = [(axis + 1) % 3, (axis + 2) % 3];
    let boxes = || ids.iter().flat_map(|&id| shapes[id as usize].boxes());
    let [us, vs] = across.map(|axis| edges(boxes(), axis));
    let (width, height) = (us.len() - 1, vs.len() - 1);
    let words = (width * height).div_ceil(64);
    let at = |edges: &[f64], value: f64| {
        edges
            .partition_point(|&edge| edge < value - EPSILON)
            .min(edges.len() - 1)
    };
    // One bit per cell between neighbouring edges, set where the face does NOT reach.
    let mut open = vec![0u64; words * ids.len()];
    for (&id, open) in ids.iter().zip(open.chunks_exact_mut(words)) {
        for cell in 0..width * height {
            open[cell / 64] |= 1 << (cell % 64);
        }
        for b in shapes[id as usize].boxes() {
            let (min, max) = (b.min_position().components(), b.max_position().components());
            for v in at(&vs, min[across[1]])..at(&vs, max[across[1]]) {
                for u in at(&us, min[across[0]])..at(&us, max[across[0]]) {
                    let cell = v * width + u;
                    open[cell / 64] &= !(1 << (cell % 64));
                }
            }
        }
    }
    let n = shapes.len();
    for (i, a) in open.chunks_exact(words).enumerate() {
        for (j, b) in open.chunks_exact(words).enumerate().skip(i) {
            let covered = a.iter().zip(b).all(|(a, b)| a & b == 0);
            let (a, b) = (ids[i] as usize, ids[j] as usize);
            occludes[a * n + b] = covered;
            occludes[b * n + a] = covered;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_core::geometry::{Direction, ShapeOp};

    /// Faces of shapes with edges on sixteenths and on thirds, some of them complements of others.
    fn shapes() -> Vec<VoxelShape> {
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let mut shapes = vec![VoxelShape::empty(), VoxelShape::block()];
        while shapes.len() < 60 {
            let mut shape = VoxelShape::empty();
            for _ in 0..=next(4) {
                let parts = if next(2) == 0 { 16 } else { 3 };
                let side = [0; 3].map(|_| {
                    let (a, b) = (next(parts), next(parts) + 1);
                    [a.min(b), a.max(b)].map(|x| x as f64 / parts as f64)
                });
                if side.iter().any(|[a, b]| a == b) {
                    continue;
                }
                // The box is the one filled cell of a grid with its own sides as edges.
                let coords = side.map(|[a, b]| vec![a, b]);
                let part = VoxelShape::from_grid(coords, &[true]).unwrap();
                shape = shape.join_unoptimized(&part, ShapeOp::OR).unwrap();
            }
            let rest = VoxelShape::block()
                .join_unoptimized(&shape, ShapeOp::ONLY_FIRST)
                .unwrap();
            shapes.extend([shape, rest]);
        }
        shapes
    }

    #[test]
    fn faces_cover_the_square_as_their_joined_shapes_do() {
        let block = VoxelShape::block();
        let mut faces = vec![VoxelShape::empty(), block.clone()];
        let cells: Vec<[u16; 6]> = shapes()
            .iter()
            .map(|shape| {
                Direction::ALL.map(|direction| {
                    let face = shape.face_shape(direction).unwrap();
                    if face.is_empty() {
                        EMPTY
                    } else if face.same_identity(&block) {
                        FULL
                    } else {
                        faces.push(face);
                        (faces.len() - 1) as u16
                    }
                })
            })
            .collect();
        let occludes = table(&faces, cells.iter().copied());
        let (mut covered, mut open) = (0, 0);
        for from in &cells {
            for to in &cells {
                for direction in 0..6 {
                    let (a, b) = (from[direction] as usize, to[direction ^ 1] as usize);
                    let union = faces[a].join_unoptimized(&faces[b], ShapeOp::OR).unwrap();
                    let expected = !block
                        .join_is_not_empty(&union, ShapeOp::ONLY_FIRST)
                        .unwrap();
                    assert_eq!(
                        occludes[a * faces.len() + b],
                        expected,
                        "{direction}: {a} {b}"
                    );
                    if expected { covered += 1 } else { open += 1 }
                }
            }
        }
        assert!(
            covered > 1000 && open > 1000,
            "{covered} covered, {open} open"
        );
    }
}
