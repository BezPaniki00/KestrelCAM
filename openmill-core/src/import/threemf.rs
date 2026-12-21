//! Import a single 3MF model part. Resolve build items and nested components
//! in model units before converting to the millimetre workpiece mesh.
use anyhow::{ensure, Context, Result};
use nalgebra::{Matrix4, Point3, Vector3};
use parry3d::shape::TriMesh;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::path::Path;

use crate::model::{StockShape, WorkpieceModel};

/// Half-cross-product magnitude threshold for degenerate triangle detection.
const DEGENERATE_THRESHOLD: f32 = 1e-10;

// ── Public API ────────────────────────────────────────────────────────────────

/// Import a `.3mf` file as a [`WorkpieceModel`].
///
/// Prefer the canonical model part, falling back to the first model XML.
/// Filter degenerate triangles after transforming each instance into mm.
pub fn import_3mf(path: &Path) -> Result<WorkpieceModel> {
    let file = std::fs::File::open(path)
        .with_context(|| format!("Cannot open 3MF: {}", path.display()))?;
    import_3mf_reader(file).with_context(|| format!("Failed to parse 3MF: {}", path.display()))
}

/// Import 3MF from any `Read + Seek` source. Useful for in-memory buffers
/// (e.g. when reading a model embedded in an `.omp` project bundle).
pub fn import_3mf_reader<R: Read + Seek>(reader: R) -> Result<WorkpieceModel> {
    let mut archive = zip::ZipArchive::new(reader).context("not a valid ZIP/3MF archive")?;
    let xml_bytes = find_model_xml(&mut archive).context("no .model XML found")?;
    build_from_xml(&xml_bytes).context("3MF mesh XML parse failed")
}

// ── ZIP extraction ────────────────────────────────────────────────────────────

const MAX_XML_BYTES: u64 = 256 * 1024 * 1024;
const MAX_VERTICES: usize = 6_000_000;
const MAX_TRIANGLES: usize = 2_000_000;
const MAX_INSTANCES: usize = 100_000;

fn find_model_xml<R: Read + Seek>(archive: &mut zip::ZipArchive<R>) -> Result<Vec<u8>> {
    let name = archive
        .file_names()
        .find(|n| n.eq_ignore_ascii_case("3D/3dmodel.model"))
        .or_else(|| {
            archive
                .file_names()
                .find(|n| n.to_ascii_lowercase().ends_with(".model"))
        })
        .context("no *.model entry found in archive")?
        .to_owned();
    let entry = archive.by_name(&name)?;
    ensure!(entry.size() <= MAX_XML_BYTES, "3MF XML exceeds 256 MiB");
    let mut buf = Vec::new();
    entry.take(MAX_XML_BYTES + 1).read_to_end(&mut buf)?;
    ensure!(buf.len() as u64 <= MAX_XML_BYTES, "3MF XML exceeds 256 MiB");
    Ok(buf)
}

fn build_from_xml(data: &[u8]) -> Result<WorkpieceModel> {
    let (vertices, indices) = parse_mesh_xml(data)?;
    let mesh = TriMesh::new(vertices, indices);
    Ok(WorkpieceModel::new(
        mesh,
        StockShape::BoundingBox {
            margin: Vector3::new(5.0, 5.0, 5.0),
        },
    ))
}

struct Instance {
    id: u32,
    transform: Matrix4<f64>,
}

#[derive(Default)]
struct Object {
    vertices: Vec<Point3<f64>>,
    triangles: Vec<[u32; 3]>,
    children: Vec<Instance>,
}

fn attr(e: &BytesStart<'_>, key: &str) -> Result<Option<String>> {
    Ok(e.try_get_attribute(key)?
        .map(|a| a.unescape_value().map(|s| s.into_owned()))
        .transpose()?)
}

fn number<T: std::str::FromStr>(e: &BytesStart<'_>, key: &str) -> Result<T> {
    let value = attr(e, key)?.with_context(|| format!("Missing 3MF attribute {key}"))?;
    value
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("Invalid 3MF attribute {key}"))
}

impl Instance {
    fn parse(e: &BytesStart<'_>) -> Result<Self> {
        for a in e.attributes() {
            ensure!(
                a?.key.local_name().as_ref() != b"path",
                "External 3MF component files are unsupported"
            );
        }
        let mut transform = Matrix4::identity();
        if let Some(raw) = attr(e, "transform")? {
            // 3MF specifies row vectors. Transpose for nalgebra column vectors.
            let mut fields = raw.split_whitespace();
            for col in 0..4 {
                for row in 0..3 {
                    let v: f64 = fields.next().context("Incomplete 3MF transform")?.parse()?;
                    ensure!(v.is_finite(), "Nonfinite 3MF transform");
                    transform[(row, col)] = v;
                }
            }
            ensure!(fields.next().is_none(), "Excess 3MF transform coefficients");
        }
        Ok(Self {
            id: number(e, "objectid")?,
            transform,
        })
    }
}

#[derive(Default)]
struct Assembly {
    vertices: Vec<Point3<f32>>,
    triangles: Vec<[u32; 3]>,
    path: Vec<u32>,
    instances: usize,
    triangles_visited: usize,
}

impl Assembly {
    fn append(
        &mut self,
        objects: &BTreeMap<u32, Object>,
        item: &Instance,
        parent: &Matrix4<f64>,
    ) -> Result<()> {
        self.instances += 1;
        ensure!(
            self.instances <= MAX_INSTANCES && self.path.len() < 64,
            "3MF component expansion limit"
        );
        ensure!(
            !self.path.contains(&item.id),
            "Cyclic 3MF component {}",
            item.id
        );
        let object = objects
            .get(&item.id)
            .with_context(|| format!("Missing 3MF object {}", item.id))?;
        let matrix = parent * item.transform;
        let det = matrix.determinant();
        ensure!(
            det.is_finite() && det != 0.,
            "Singular or invalid 3MF transform"
        );
        if !object.children.is_empty() {
            self.path.push(item.id);
            for child in &object.children {
                self.append(objects, child, &matrix)?;
            }
            self.path.pop();
            return Ok(());
        }
        let start = self.vertices.len();
        ensure!(
            start + object.vertices.len() <= MAX_VERTICES,
            "3MF vertex limit exceeded"
        );
        self.triangles_visited += object.triangles.len();
        ensure!(
            self.triangles_visited <= MAX_TRIANGLES,
            "3MF triangle limit exceeded"
        );
        for point in &object.vertices {
            let p = matrix.transform_point(point);
            ensure!(
                p.iter().all(|v| v.is_finite() && v.abs() < 1e9),
                "Invalid transformed 3MF vertex"
            );
            self.vertices.push(p.cast());
        }
        for face in &object.triangles {
            let mut tri = face.map(|i| start as u32 + i);
            if det < 0. {
                tri.swap(1, 2);
            }
            let [a, b, c] = tri.map(|i| self.vertices[i as usize]);
            if (b - a).cross(&(c - a)).norm() >= DEGENERATE_THRESHOLD {
                self.triangles.push(tri);
            }
        }
        Ok(())
    }
}

fn parse_mesh_xml(data: &[u8]) -> Result<(Vec<Point3<f32>>, Vec<[u32; 3]>)> {
    let mut reader = Reader::from_reader(data);
    let mut objects = BTreeMap::<u32, Object>::new();
    let mut build = Vec::new();
    let mut has_build = false;
    let mut current = None;
    let mut unit = None;
    let mut stack = Vec::<Vec<u8>>::new();
    let (mut vertex_count, mut triangle_count) = (0usize, 0usize);
    loop {
        let event = reader.read_event()?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let name = e.local_name();
                let parent = stack.last().map(Vec::as_slice).unwrap_or_default();
                match name.as_ref() {
                    b"model" => {
                        ensure!(unit.is_none() && stack.is_empty(), "Invalid 3MF root");
                        unit = Some(match attr(&e, "unit")?.as_deref() {
                            None | Some("millimeter") => 1.,
                            Some("micron") => 0.001,
                            Some("centimeter") => 10.,
                            Some("inch") => 25.4,
                            Some("foot") => 304.8,
                            Some("meter") => 1000.,
                            _ => anyhow::bail!("Unknown 3MF unit"),
                        });
                    }
                    b"object" if parent == b"resources" => {
                        ensure!(objects.len() < MAX_INSTANCES, "3MF object limit");
                        let id: u32 = number(&e, "id")?;
                        ensure!(
                            !empty && current.is_none() && id > 0 && !objects.contains_key(&id),
                            "Empty, nested or duplicate 3MF object {id}"
                        );
                        current = Some(id);
                        objects.insert(id, Object::default());
                    }
                    b"build" if parent == b"model" => {
                        ensure!(!has_build, "Duplicate 3MF build");
                        has_build = true;
                    }
                    b"item" if parent == b"build" => {
                        ensure!(build.len() < MAX_INSTANCES, "3MF build limit");
                        build.push(Instance::parse(&e)?);
                    }
                    b"vertex" | b"triangle" | b"component" => {
                        let object = current
                            .and_then(|id| objects.get_mut(&id))
                            .context("3MF data outside object")?;
                        match name.as_ref() {
                            b"vertex" if parent == b"vertices" => {
                                vertex_count += 1;
                                ensure!(vertex_count <= MAX_VERTICES, "3MF vertex limit exceeded");
                                let p = Point3::<f64>::new(
                                    number(&e, "x")?,
                                    number(&e, "y")?,
                                    number(&e, "z")?,
                                );
                                ensure!(p.iter().all(|v| v.is_finite()), "Nonfinite 3MF vertex");
                                object.vertices.push(p);
                            }
                            b"triangle" if parent == b"triangles" => {
                                triangle_count += 1;
                                ensure!(
                                    triangle_count <= MAX_TRIANGLES,
                                    "3MF triangle limit exceeded"
                                );
                                let tri = [number(&e, "v1")?, number(&e, "v2")?, number(&e, "v3")?];
                                ensure!(
                                    tri.iter().all(|&id| (id as usize) < object.vertices.len()),
                                    "Invalid local 3MF index"
                                );
                                object.triangles.push(tri);
                            }
                            b"component" if parent == b"components" => {
                                ensure!(
                                    object.children.len() < MAX_INSTANCES,
                                    "3MF component limit"
                                );
                                object.children.push(Instance::parse(&e)?);
                            }
                            _ => anyhow::bail!("Misplaced 3MF mesh or component data"),
                        }
                    }
                    _ => {}
                }
                if !empty {
                    ensure!(stack.len() < 128, "3MF XML nesting limit");
                    stack.push(name.as_ref().to_vec());
                }
            }
            Event::End(e) => {
                if e.local_name().as_ref() == b"object" {
                    let id = current.take().context("Unexpected 3MF object end")?;
                    let object = &objects[&id];
                    ensure!(
                        if object.children.is_empty() {
                            !object.triangles.is_empty()
                        } else {
                            object.vertices.is_empty() && object.triangles.is_empty()
                        },
                        "3MF object {id} needs either a mesh or components"
                    );
                }
                stack.pop().context("Unexpected 3MF closing tag")?;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(stack.is_empty(), "Incomplete 3MF XML");
    let scale = Matrix4::new_scaling(unit.context("Missing 3MF model")?);
    if !has_build {
        // Old OpenMill fixtures omitted <build> for standalone meshes.
        let children: std::collections::BTreeSet<_> = objects
            .values()
            .flat_map(|o| o.children.iter().map(|child| child.id))
            .collect();
        for &id in objects.keys().filter(|id| !children.contains(*id)) {
            build.push(Instance {
                id,
                transform: Matrix4::identity(),
            });
        }
    }
    let mut result = Assembly::default();
    for item in &build {
        result.append(&objects, item, &scale)?;
    }
    ensure!(
        !result.triangles.is_empty(),
        "3MF build has no non-degenerate triangles"
    );
    Ok((result.vertices, result.triangles))
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal in-memory 3MF XML string for a single triangle.
    fn single_triangle_xml() -> &'static [u8] {
        br#"<?xml version="1.0" encoding="UTF-8"?>
<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
  <resources>
    <object id="1" type="model">
      <mesh>
        <vertices>
          <vertex x="0" y="0" z="0"/>
          <vertex x="10" y="0" z="0"/>
          <vertex x="0" y="10" z="0"/>
        </vertices>
        <triangles>
          <triangle v1="0" v2="1" v3="2"/>
        </triangles>
      </mesh>
    </object>
  </resources>
</model>"#
    }

    #[test]
    fn assembly_uses_only_build_instances_and_preserves_winding_in_mm() {
        let xml = br#"<model unit="inch"><resources>
          <object id="1"><mesh><vertices>
          <vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/>
          </vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object>
          <object id="2"><components>
            <component objectid="1" transform="1 0 0 0 1 0 0 0 1 2 0 0"/>
          </components></object>
          <object id="3"><components><component objectid="1" transform="1 0 0 0 1 0 0 0 1 100 0 0"/></components></object>
          </resources><build>
          <item objectid="2" transform="0 1 0 -1 0 0 0 0 1 5 0 1"/>
          <item objectid="1" transform="-1 0 0 0 1 0 0 0 1 0 0 0"/>
          </build></model>"#;
        use std::io::{Cursor, Write};
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("3D/3dmodel.model", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(xml).unwrap();
        let model = import_3mf_reader(zip.finish().unwrap()).unwrap();
        let vertices = model.mesh.vertices();
        assert_eq!(model.mesh.indices(), &[[0, 1, 2], [3, 5, 4]]);
        assert!((vertices[0] - Point3::new(127., 50.8, 25.4)).norm() < 1e-4);
        assert!((vertices[1] - Point3::new(127., 76.2, 25.4)).norm() < 1e-4);
        assert!((vertices[4].x + 25.4).abs() < 1e-4);
        assert_eq!(model.aabb.maxs.x, 127.);
    }

    #[test]
    fn units_apply_once_to_independent_mesh_indices() {
        let source = std::str::from_utf8(single_triangle_xml()).unwrap();
        let object = &source[source.find("<object").unwrap()..source.find("</resources>").unwrap()];
        for (unit, scale) in [
            ("micron", 0.001),
            ("millimeter", 1.),
            ("centimeter", 10.),
            ("inch", 25.4),
            ("foot", 304.8),
            ("meter", 1000.),
        ] {
            let second = object
                .replace("id=\"1\"", "id=\"2\"")
                .replace("x=\"10\"", "x=\"20\"");
            let xml = format!(
                r#"<model unit="{unit}"><resources>{object}{second}</resources>
                <build><item objectid="1"/><item objectid="2"/></build></model>"#
            );
            let (vertices, triangles) = parse_mesh_xml(xml.as_bytes()).unwrap();
            assert_eq!(triangles, [[0, 1, 2], [3, 4, 5]]);
            assert!((vertices[4].x / scale - 20.).abs() < 1e-4);
        }
    }

    #[test]
    fn invalid_3mf_references_units_and_matrices_are_rejected() {
        let base = std::str::from_utf8(single_triangle_xml()).unwrap();
        for bad in [
            base.replace("<model ", "<model unit=\"furlong\" "),
            base.replace("v3=\"2\"", "v3=\"3\""),
            base.replace("</model>", "<build><item objectid=\"2\"/></build></model>"),
            base.replace("</model>", "<build><item objectid=\"1\" transform=\"1 2 3\"/></build></model>"),
            base.replace("</resources>", "<object id=\"2\"><components><component objectid=\"2\"/></components></object></resources><build><item objectid=\"2\"/></build>"),
        ] {
            assert!(parse_mesh_xml(bad.as_bytes()).is_err());
        }
    }

    #[test]
    fn parse_single_triangle() {
        let (verts, indices) = parse_mesh_xml(single_triangle_xml()).unwrap();
        assert_eq!(verts.len(), 3);
        assert_eq!(indices.len(), 1);
        assert_eq!(indices[0], [0, 1, 2]);
    }

    #[test]
    fn degenerate_triangle_filtered_in_xml() {
        // A valid triangle followed by a degenerate one (v0 == v1 == v2 == 0)
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
  <resources>
    <object id="1">
      <mesh>
        <vertices>
          <vertex x="0" y="0" z="0"/>
          <vertex x="10" y="0" z="0"/>
          <vertex x="0" y="10" z="0"/>
        </vertices>
        <triangles>
          <triangle v1="0" v2="1" v3="2"/>
          <triangle v1="0" v2="0" v3="0"/>
        </triangles>
      </mesh>
    </object>
  </resources>
</model>"#;
        let (_, indices) = parse_mesh_xml(xml).unwrap();
        assert_eq!(indices.len(), 1, "degenerate triangle should be filtered");
    }
}
