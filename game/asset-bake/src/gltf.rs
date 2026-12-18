//! glTF model baking (LLP 1183.007 L6).

use crate::gltf_accessor::Accessor;
use crate::gltf_json::{Json, Result};
use crate::Fault;
use exact_game_asset::model::{self, Material, Node, Part, NONE};
use exact_game_core::data::fnv1a;

/// A flattened model and the relative picture paths its materials name.
pub struct BakedModel {
    pub record: Vec<u8>,
    pub pictures: Vec<PictureSource>,
    pub clips: Vec<exact_game_clips::Clip>,
}

/// A picture is shared by path and colour space across every model naming it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PictureSource {
    pub path: String,
    pub srgb: bool,
}

impl PictureSource {
    pub fn name(&self) -> String {
        format!(
            "{}#{}",
            self.path,
            if self.srgb { "colour" } else { "data" }
        )
    }
}

pub(crate) fn references(bytes: &[u8], path: &str) -> Result<Vec<PictureSource>> {
    let (json, _) = crate::gltf_document::read(bytes)?;
    Ok(materials(&json, path)?.1)
}

/// Reads binary glTF, refusing unsupported or malformed input before output
/// allocation. Picture paths are relative to the assets directory.
pub fn bake(bytes: &[u8], path: &str) -> std::result::Result<BakedModel, Fault> {
    bake_at(bytes, path, 60)
}

/// Bakes a model at the game's tick rate. Animation keys round to the nearest
/// tick (ties upward); collisions refuse. Length rounds up, to at least one tick.
pub fn bake_at(bytes: &[u8], path: &str, hz: u32) -> std::result::Result<BakedModel, Fault> {
    let (json, bin) = crate::gltf_document::read(bytes).map_err(model_fault)?;
    if json
        .get("asset")
        .get("version")
        .text()
        .map_err(model_fault)?
        != "2.0"
    {
        return Err(model_fault("expected glTF 2.0"));
    }
    if !json
        .get("extensionsRequired")
        .optional_list()
        .map_err(model_fault)?
        .is_empty()
    {
        return Err(model_fault("required extensions are unsupported"));
    }
    let animated = !json
        .get("skins")
        .optional_list()
        .map_err(model_fault)?
        .is_empty()
        || !json
            .get("animations")
            .optional_list()
            .map_err(model_fault)?
            .is_empty();
    if animated {
        crate::gltf_motion::build(&json, &bin, path, hz)
    } else {
        geometry(&json, &bin, path, false)
            .map(|v| v.0)
            .map_err(model_fault)
    }
}

pub(crate) fn model_fault(why: &'static str) -> Fault {
    Fault::new(
        "A-model",
        why.into(),
        "export glTF (.gltf or .glb), indexed triangles, embedded geometry and PNG pictures",
    )
}

pub(crate) fn geometry(
    json: &Json,
    bin: &[u8],
    path: &str,
    animated: bool,
) -> Result<(BakedModel, Vec<u32>)> {
    let (materials, pictures) = materials(json, path)?;
    let mut meshes = Vec::new();
    for mesh in json.get("meshes").list()? {
        let mut primitives = Vec::new();
        for p in mesh.get("primitives").list()? {
            if p.get("mode").index_or(4)? != 4 || !p.get("targets").absent() {
                return Err("export triangles without morph targets");
            }
            let attributes = p.get("attributes");
            if !animated
                && (!attributes.get("JOINTS_0").absent() || !attributes.get("WEIGHTS_0").absent())
            {
                return Err("export rigid geometry without joint or weight attributes");
            }
            let attribute = |name: &str| Accessor::read(json, bin, attributes.get(name).index()?);
            let position = attribute("POSITION")?;
            let normal = attribute("NORMAL")?;
            if [position.kind, normal.kind] != [5126; 2]
                || [position.components, normal.components] != [3; 2]
                || normal.count != position.count
            {
                return Err("POSITION and NORMAL must be matching float VEC3 accessors");
            }
            let colour = if attributes.get("COLOR_0").absent() {
                None
            } else {
                Some(attribute("COLOR_0")?)
            };
            let uv = if attributes.get("TEXCOORD_0").absent() {
                None
            } else {
                Some(attribute("TEXCOORD_0")?)
            };
            for (a, colour) in [(colour, true), (uv, false)] {
                if let Some(a) = a {
                    let components = if colour {
                        (3..=4).contains(&a.components)
                    } else {
                        a.components == 2
                    };
                    let kind =
                        a.kind == 5126 || ((a.kind == 5121 || a.kind == 5123) && a.normalized);
                    if !components || !kind || a.count != position.count {
                        return Err("invalid colour or texture coordinate accessor");
                    }
                }
            }
            let material = p.get("material").index_or(materials.len() - 1)?;
            let m = materials
                .get(material)
                .ok_or("material index past materials")?;
            if m.pictures.iter().any(|p| p[0] != NONE) && uv.is_none() {
                return Err("material names TEXCOORD_0 but its mesh lacks it");
            }
            let indices = Accessor::read(json, bin, p.get("indices").index()?)?;
            if ![5121, 5123, 5125].contains(&indices.kind)
                || indices.components != 1
                || indices.normalized
                || !indices.count.is_multiple_of(3)
            {
                return Err("indices must be unsigned triangle indices");
            }
            for i in 0..indices.count {
                if indices.index(i) as usize >= position.count {
                    return Err("index past its vertices");
                }
            }
            primitives.push(Primitive {
                position,
                normal,
                colour,
                uv,
                indices,
                material,
            });
        }
        meshes.push(primitives);
    }
    let (nodes, worlds, _) = nodes(json, animated)?;
    let (mut vertex_count, mut index_count) = (0u64, 0u64);
    for n in &nodes {
        if n.mesh == NONE {
            continue;
        }
        for p in meshes
            .get(n.mesh as usize)
            .ok_or("node names a missing mesh")?
        {
            vertex_count += p.position.count as u64;
            index_count += p.indices.count as u64;
        }
    }
    let bound = vertex_count * 36
        + index_count * 4
        + materials.len() as u64 * 144
        + nodes.len() as u64 * 80
        + pictures.len() as u64 * 8
        + 40;
    if bound > model::MAX_BYTES as u64 || vertex_count == 0 {
        return Err("flattened model exceeds 128 MiB or has no geometry");
    }
    let mut geometry: Vec<(Vec<u8>, Vec<u32>)> = (0..materials.len())
        .map(|_| (Vec::new(), Vec::new()))
        .collect();
    let mut group_material: Vec<usize> = (0..materials.len()).collect();
    let mut group_node = vec![NONE; materials.len()];
    for (node_index, (node, world)) in nodes.iter().zip(worlds).enumerate() {
        if node.mesh == NONE {
            continue;
        }
        let world = if animated { IDENTITY } else { world };
        let (inverse, determinant) = inverse(world)?;
        for p in &meshes[node.mesh as usize] {
            let group = if animated {
                geometry.push((Vec::new(), Vec::new()));
                group_material.push(p.material);
                group_node.push(node_index as u32);
                geometry.len() - 1
            } else {
                p.material
            };
            let (vertices, indices) = &mut geometry[group];
            let base = (vertices.len() / 36) as u32;
            for i in 0..p.position.count {
                let at = transform(world, p.position.vector(i)?, 1.0);
                let n = p.normal.vector(i)?;
                let normal = [0, 1, 2].map(|j| {
                    inverse[j * 4] * n[0] + inverse[j * 4 + 1] * n[1] + inverse[j * 4 + 2] * n[2]
                });
                let length = normal.iter().map(|v| v * v).sum::<f32>().sqrt();
                if !length.is_finite() || length == 0.0 || !at.iter().all(|v| v.is_finite()) {
                    return Err("degenerate or non-finite transformed vertex");
                }
                for v in at.into_iter().chain(normal.map(|v| v / length)) {
                    vertices.extend(v.to_le_bytes());
                }
                let colour = match p.colour {
                    Some(a) => a.vector(i)?,
                    None => [1.0; 4],
                };
                for c in colour {
                    vertices.push((c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                }
                let uv = match p.uv {
                    Some(a) => a.vector(i)?,
                    None => [0.0; 4],
                };
                for v in &uv[..2] {
                    vertices.extend(v.to_le_bytes());
                }
            }
            for i in (0..p.indices.count).step_by(3) {
                let order = if determinant < 0.0 {
                    [0, 2, 1]
                } else {
                    [0, 1, 2]
                };
                indices.extend(order.map(|j| base + p.indices.index(i + j)));
            }
        }
    }
    let (mut vertices, mut indices, mut parts) = (Vec::new(), Vec::new(), Vec::new());
    let mut binding_nodes = Vec::new();
    for (group, (v, ix)) in geometry.into_iter().enumerate() {
        if v.is_empty() {
            continue;
        }
        let mut bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
        for row in v.chunks_exact(36) {
            for j in 0..3 {
                let f = f32::from_le_bytes(row[j * 4..j * 4 + 4].try_into().expect("vertex"));
                bounds[0][j] = bounds[0][j].min(f);
                bounds[1][j] = bounds[1][j].max(f);
            }
        }
        parts.push(Part {
            vertices: [(vertices.len() / 36) as u32, (v.len() / 36) as u32],
            indices: [indices.len() as u32, ix.len() as u32],
            material: group_material[group] as u32,
            bounds,
        });
        binding_nodes.push(group_node[group]);
        vertices.extend(v);
        indices.extend(ix);
    }
    let handles: Vec<u64> = pictures
        .iter()
        .map(|p| fnv1a(p.name().as_bytes()))
        .collect();
    let record = model::write(&vertices, &indices, &parts, &materials, &nodes, &handles)
        .map_err(|_| "flattened record violates its limits")?;
    Ok((
        BakedModel {
            record,
            pictures,
            clips: Vec::new(),
        },
        binding_nodes,
    ))
}

struct Primitive<'a> {
    position: Accessor<'a>,
    normal: Accessor<'a>,
    colour: Option<Accessor<'a>>,
    uv: Option<Accessor<'a>>,
    indices: Accessor<'a>,
    material: usize,
}

fn materials(json: &Json, path: &str) -> Result<(Vec<Material>, Vec<PictureSource>)> {
    let (mut out, mut pictures) = (Vec::new(), Vec::new());
    let rows = json.get("materials").optional_list()?;
    if rows.len() >= 65535 {
        return Err("too many materials");
    }
    // An omitted primitive material uses the glTF default, after named ones.
    let default_needed = json.get("meshes").list()?.iter().any(|m| {
        m.get("primitives")
            .optional_list()
            .is_ok_and(|ps| ps.iter().any(|p| p.get("material").absent()))
    });
    for m in rows.iter().chain(default_needed.then_some(&Json::Null)) {
        let pbr = m.get("pbrMetallicRoughness");
        let flags = match m.get("alphaMode") {
            Json::Null => 0,
            a => match a.text()? {
                "OPAQUE" => 0,
                "MASK" => 1,
                "BLEND" => 2,
                _ => return Err("invalid alpha mode"),
            },
        } | (u32::from(m.get("doubleSided").flag()?) << 2);
        let mut material = Material {
            base: pbr.get("baseColorFactor").floats([1.0; 4])?,
            emissive: m.get("emissiveFactor").floats([0.0; 3])?,
            metallic: pbr.get("metallicFactor").float_or(1.0)?,
            roughness: pbr.get("roughnessFactor").float_or(1.0)?,
            cutoff: m.get("alphaCutoff").float_or(0.5)?,
            flags,
            normal_scale: m.get("normalTexture").get("scale").float_or(1.0)?,
            occlusion_strength: m.get("occlusionTexture").get("strength").float_or(1.0)?,
            pictures: [[NONE, 0]; 5],
        };
        for (slot, info) in [
            pbr.get("baseColorTexture"),
            m.get("normalTexture"),
            pbr.get("metallicRoughnessTexture"),
            m.get("emissiveTexture"),
            m.get("occlusionTexture"),
        ]
        .into_iter()
        .enumerate()
        {
            if info.absent() {
                continue;
            }
            if info.get("texCoord").index_or(0)? != 0 {
                return Err("only TEXCOORD_0 is supported; export that coordinate set");
            }
            let texture = json.get("textures").at(info.get("index").index()?)?;
            let image = json.get("images").at(texture.get("source").index()?)?;
            let uri = image.get("uri");
            if uri.absent() && !image.get("bufferView").absent() {
                return Err("re-export the model with a relative PNG URI for the embedded image");
            }
            let name = PictureSource {
                path: picture_path(path, uri.text()?)?,
                srgb: slot == 0 || slot == 3,
            };
            let index = pictures.iter().position(|p| p == &name).unwrap_or_else(|| {
                pictures.push(name);
                pictures.len() - 1
            });
            let sampler = match texture.get("sampler") {
                Json::Null => &Json::Null,
                sampler => json.get("samplers").at(sampler.index()?)?,
            };
            let wrap = |name| -> Result<u32> {
                match sampler.get(name).index_or(10497)? {
                    33071 => Ok(0),
                    10497 => Ok(1),
                    33648 => Ok(2),
                    _ => Err("invalid sampler addressing"),
                }
            };
            if sampler.get("magFilter").index_or(9729)? != 9729
                || sampler.get("minFilter").index_or(9987)? != 9987
            {
                return Err("export sampler magFilter LINEAR (9729) and minFilter LINEAR_MIPMAP_LINEAR (9987)");
            }
            material.pictures[slot] = [index as u32, wrap("wrapS")? | (wrap("wrapT")? << 2)];
        }
        out.push(material);
    }
    if out.is_empty() {
        return Err("model has no material or primitive");
    }
    Ok((out, pictures))
}

fn picture_path(path: &str, uri: &str) -> Result<String> {
    let mut decoded = Vec::new();
    let mut bytes = uri.as_bytes().iter().copied();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [
                bytes.next().ok_or("truncated URI escape")?,
                bytes.next().ok_or("truncated URI escape")?,
            ];
            let hex = std::str::from_utf8(&hex).map_err(|_| "invalid URI escape")?;
            decoded.push(u8::from_str_radix(hex, 16).map_err(|_| "invalid URI escape")?);
        } else {
            decoded.push(b);
        }
    }
    let uri = std::str::from_utf8(&decoded).map_err(|_| "invalid picture URI")?;
    if uri.starts_with('/') || uri.contains([':', '\\', '?', '#', '\0']) {
        return Err("picture URI must be a relative PNG path");
    }
    let mut parts: Vec<&str> = path
        .rsplit_once('/')
        .map_or("", |p| p.0)
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    for p in uri.split('/') {
        match p {
            "" | "." => (),
            ".." => {
                parts.pop().ok_or("picture URI escapes assets")?;
            }
            p => parts.push(p),
        }
    }
    let path = parts.join("/");
    if !path.to_ascii_lowercase().ends_with(".png") {
        return Err("picture is not a PNG; export a PNG beside the model");
    }
    Ok(path)
}

const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

pub(crate) type Hierarchy = (Vec<Node>, Vec<[f32; 16]>, Vec<usize>);

pub(crate) fn nodes(json: &Json, animated: bool) -> Result<Hierarchy> {
    let source = json.get("nodes").list()?;
    if source.len() > 65535 {
        return Err("too many nodes");
    }
    let scene = json.get("scenes").at(json.get("scene").index_or(0)?)?;
    let mut stack = Vec::new();
    for n in scene.get("nodes").list()?.iter().rev() {
        stack.push((n.index()?, NONE, IDENTITY));
    }
    let (mut out, mut worlds, mut seen) = (Vec::new(), Vec::new(), vec![false; source.len()]);
    let mut sources = Vec::new();
    while let Some((i, parent, world)) = stack.pop() {
        let n = source.get(i).ok_or("node index past nodes")?;
        if seen[i] {
            return Err("node has a cycle or more than one parent");
        }
        seen[i] = true;
        if (!animated && !n.get("skin").absent()) || !n.get("weights").absent() {
            return Err("rigid nodes cannot name a skin or morph weights");
        }
        let matrix = matrix(n)?;
        let world = multiply(world, matrix);
        let name = if n.get("name").absent() {
            0
        } else {
            fnv1a(n.get("name").text()?.as_bytes())
        };
        let mesh = n.get("mesh").index_or(NONE as usize)? as u32;
        let index = out.len() as u32;
        out.push(Node {
            name,
            parent,
            mesh,
            matrix,
        });
        worlds.push(world);
        sources.push(i);
        for child in n.get("children").optional_list()?.iter().rev() {
            stack.push((child.index()?, index, world));
        }
        if stack.len() > source.len() {
            return Err("node edges exceed a tree");
        }
    }
    Ok((out, worlds, sources))
}

fn matrix(n: &Json) -> Result<[f32; 16]> {
    if !n.get("matrix").absent() {
        if ["translation", "rotation", "scale"]
            .iter()
            .any(|k| !n.get(k).absent())
        {
            return Err("node mixes matrix and TRS");
        }
        let m = n.get("matrix").floats(IDENTITY)?;
        if [m[3], m[7], m[11], m[15]] != [0.0, 0.0, 0.0, 1.0] {
            return Err("node matrix is not affine");
        }
        return Ok(m.map(canonical));
    }
    let t = n.get("translation").floats([0.0; 3])?;
    let s = n.get("scale").floats([1.0; 3])?;
    let [x, y, z, w] = n.get("rotation").floats([0.0, 0.0, 0.0, 1.0])?;
    let length = x * x + y * y + z * z + w * w;
    if !(0.998..=1.0021).contains(&length) {
        return Err("node quaternion is not unit length");
    }
    let mut m = [
        1.0 - 2.0 * (y * y + z * z),
        2.0 * (x * y + z * w),
        2.0 * (x * z - y * w),
        0.0,
        2.0 * (x * y - z * w),
        1.0 - 2.0 * (x * x + z * z),
        2.0 * (y * z + x * w),
        0.0,
        2.0 * (x * z + y * w),
        2.0 * (y * z - x * w),
        1.0 - 2.0 * (x * x + y * y),
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ];
    for j in 0..3 {
        for i in 0..3 {
            m[j * 4 + i] *= s[j];
        }
    }
    Ok(m.map(canonical))
}

fn canonical(v: f32) -> f32 {
    if v == 0.0 {
        0.0
    } else {
        v
    }
}

fn multiply(a: [f32; 16], b: [f32; 16]) -> [f32; 16] {
    std::array::from_fn(|i| (0..4).map(|k| a[k * 4 + i % 4] * b[i / 4 * 4 + k]).sum())
}

fn transform(m: [f32; 16], v: [f32; 4], w: f32) -> [f32; 3] {
    std::array::from_fn(|i| m[i] * v[0] + m[4 + i] * v[1] + m[8 + i] * v[2] + m[12 + i] * w)
}

fn inverse(m: [f32; 16]) -> Result<([f32; 16], f32)> {
    let [a, b, c, d, e, f, g, h, i] = [m[0], m[4], m[8], m[1], m[5], m[9], m[2], m[6], m[10]];
    let determinant = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if !determinant.is_finite() || determinant == 0.0 {
        return Err("singular node transform");
    }
    let mut out = IDENTITY;
    for (at, v) in [0, 4, 8, 1, 5, 9, 2, 6, 10].into_iter().zip([
        e * i - f * h,
        c * h - b * i,
        b * f - c * e,
        f * g - d * i,
        a * i - c * g,
        c * d - a * f,
        d * h - e * g,
        b * g - a * h,
        a * e - b * d,
    ]) {
        out[at] = v / determinant;
    }
    Ok((out, determinant))
}
