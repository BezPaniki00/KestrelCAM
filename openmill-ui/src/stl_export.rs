//! Binary-STL writer for the iso-surface mesh produced by the
//! marching-cubes compute shader.
//!
//! The MC pipeline writes 9 floats per vertex
//! (position.xyz + normal.xyz + color.xyz) in triangle order — every
//! three consecutive vertices belong to one triangle. This module
//! reformats that into standard binary STL:
//!
//! ```text
//! offset  size   field
//! 0       80     ASCII header (any text)
//! 80      4      u32 triangle count
//! per tri 50     normal.xyz (3 × f32) + v0.xyz + v1.xyz + v2.xyz (9 × f32) + u16 attribute
//! ```
//!
//! STL is the de-facto exchange format for "here's the shape of the
//! stock after machining" — every CAM viewer, FreeCAD's Mesh
//! workbench, and most slicers consume it.
//!
//! The vertices come from a GPU readback; their coordinates are
//! already in **workpiece millimetres** (the same frame the
//! voxel-volume shader uses). Surface accuracy depends on voxel pitch.

use nalgebra::Vector3;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

/// Vertex stride from `MarchingCubes::FLOATS_PER_VERTEX`. Kept as a
/// local constant so the writer doesn't depend on the
/// `marching_cubes` module's internals.
const FLOATS_PER_VERTEX: usize = 9;

fn write_header(writer: &mut impl Write, triangle_count: u32) -> std::io::Result<()> {
    let mut header = [0u8; 80];
    let banner = b"OpenMill binary STL";
    header[..banner.len()].copy_from_slice(banner);
    writer.write_all(&header)?;
    writer.write_all(&triangle_count.to_le_bytes())
}

pub fn mesh_to_binary_stl(mesh: &parry3d::shape::TriMesh) -> anyhow::Result<Vec<u8>> {
    let count = mesh.indices().len();
    anyhow::ensure!(
        count <= (256 * 1024 * 1024 - 84) / 50,
        "Relief mesh exceeds the project model size limit"
    );
    let mut bytes = Vec::with_capacity(84 + 50 * count);
    write_header(&mut bytes, count as u32)?;
    for triangle in mesh.triangles() {
        let normal = (triangle.b - triangle.a).cross(&(triangle.c - triangle.a));
        let normal = normal.try_normalize(f32::EPSILON).unwrap_or_default();
        for vector in [
            normal,
            triangle.a.coords,
            triangle.b.coords,
            triangle.c.coords,
        ] {
            for value in vector.iter() {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&[0, 0]);
    }
    Ok(bytes)
}

pub struct BinaryStlWriter<'a> {
    output: BufWriter<&'a mut std::fs::File>,
    count: u32,
}

impl BinaryStlWriter<'_> {
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Append triangles from a GPU readback (nine floats per vertex).
    pub fn append(&mut self, vertex_data: &[f32]) -> anyhow::Result<()> {
        let triangles = vertex_data.chunks_exact(3 * FLOATS_PER_VERTEX);
        anyhow::ensure!(
            triangles.remainder().is_empty(),
            "The stock surface contains an incomplete triangle"
        );
        self.count = self
            .count
            .checked_add(u32::try_from(triangles.len())?)
            .ok_or_else(|| anyhow::anyhow!("The stock exceeds the binary STL triangle limit"))?;
        for triangle in triangles {
            let [a, b, c]: [Vector3<f32>; 3] = std::array::from_fn(|i| {
                let start = i * FLOATS_PER_VERTEX;
                Vector3::from_column_slice(&triangle[start..start + 3])
            });
            let normal = (b - a)
                .cross(&(c - a))
                .try_normalize(0.0)
                .unwrap_or_default();
            for vector in [normal, a, b, c] {
                for value in vector.iter() {
                    self.output.write_all(&value.to_le_bytes())?;
                }
            }
            self.output.write_all(&[0u8, 0u8])?;
        }
        Ok(())
    }
}

/// Stream triangles to a temporary file beside the requested destination.
/// Publish the STL after all batches and the final triangle count are written.
pub fn write_binary_stl(
    path: &Path,
    emit: impl FnOnce(&mut BinaryStlWriter<'_>) -> anyhow::Result<()>,
) -> anyhow::Result<usize> {
    let mut count = 0;
    openmill_core::persistence::write_atomic_with(path, |file| {
        let mut writer = BinaryStlWriter {
            output: BufWriter::new(file),
            count: 0,
        };
        write_header(&mut writer.output, 0)?;
        emit(&mut writer)?;
        writer.output.seek(SeekFrom::Start(80))?;
        writer.output.write_all(&writer.count.to_le_bytes())?;
        writer.output.flush()?;
        count = writer.count;
        Ok(())
    })?;
    Ok(count as usize)
}

// ── Tests ───────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_relief_mesh_can_be_reimported_from_binary_stl() {
        let field = openmill_core::Heightfield {
            cols: 3,
            rows: 3,
            origin: [0.0, 0.0],
            pixel_size_mm: 1.0,
            z: vec![0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0],
        };
        let mesh = field.to_tri_mesh(-1.0).unwrap();
        let mut reader = std::io::Cursor::new(mesh_to_binary_stl(&mesh).unwrap());
        let imported = openmill_core::import_stl_reader(&mut reader).unwrap();
        assert_eq!(imported.aabb, *mesh.local_aabb());
        assert_eq!(imported.mesh.indices().len(), mesh.indices().len());
    }

    /// Minimal sanity check: one triangle in, one triangle out, file
    /// size matches the binary STL spec (84 + 50 bytes).
    #[test]
    fn writes_single_triangle() {
        let verts = vec![
            // v0
            0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 1.0, 1.0, 1.0, // v1
            1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 1.0, 1.0, 1.0, // v2
            0.0, 1.0, 0.0, 0.0, 0.0, -1.0, 1.0, 1.0, 1.0,
        ];
        let path = std::env::temp_dir().join("openmill_stl_writer_test.stl");
        let count = write_binary_stl(&path, |writer| writer.append(&verts)).expect("write");
        assert_eq!(count, 1);
        let bytes = std::fs::read(&path).expect("read");
        assert_eq!(bytes.len(), 84 + 50, "header + count + one triangle");
        // Count word at offset 80 must be 1.
        let count_word = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]);
        assert_eq!(count_word, 1);
        assert_eq!(&bytes[92..96], &1.0_f32.to_le_bytes());
        // Last 2 bytes are the attribute u16 (must be zero).
        assert_eq!(&bytes[bytes.len() - 2..], &[0, 0]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn empty_input_writes_empty_stl() {
        let path = std::env::temp_dir().join("openmill_stl_empty_test.stl");
        let count = write_binary_stl(&path, |_| Ok(())).expect("write");
        assert_eq!(count, 0);
        let bytes = std::fs::read(&path).expect("read");
        // 80-byte header + 4-byte triangle count, nothing else.
        assert_eq!(bytes.len(), 84);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_incomplete_batch_leaves_the_previous_file_intact() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("stock.stl");
        std::fs::write(&path, b"previous file").unwrap();
        let result = write_binary_stl(&path, |writer| {
            writer.append(&[0.0; 27])?;
            writer.append(&[0.0; 8])
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"previous file");
    }
}
