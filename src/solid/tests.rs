//! What a scene may say, and what a broken or hostile model file can do: be refused.

use serde_json::{json, Value};

use super::*;
use crate::contract::{KeyEase, Keyframe};

/// A .glb of this description and these bytes.
fn glb(json: &Value, bin: &[u8]) -> Vec<u8> {
    let mut text = serde_json::to_vec(json).unwrap();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut bin = bin.to_vec();
    bin.resize(bin.len().next_multiple_of(4), 0);
    let mut out = b"glTF".to_vec();
    for n in [2, 28 + text.len() + bin.len(), text.len()] {
        out.extend((n as u32).to_le_bytes());
    }
    out.extend(b"JSON");
    out.extend(text);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

type Read = (Vec<glb::Part>, Vec<Option<Arc<glb::Pic>>>);

/// The file read for a scene of so many triangles.
fn read(file: &[u8], triangles: usize) -> std::result::Result<Read, String> {
    glb::read(file, &mut glb::Room { triangles, corners: 3 * triangles, ..Default::default() })
}

/// One triangle, two wide and one high, with a picture of one pixel.
fn triangle() -> (Value, Vec<u8>) {
    let mut bin: Vec<u8> = [[0.0f32, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 1.0, 0.0]].iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
    bin.extend([0u16, 1, 2, 0].iter().flat_map(|v| v.to_le_bytes()));
    let png = crate::image::encode_rgba_png(1, 1, &[255, 0, 0, 255]).unwrap();
    bin.extend(&png);
    let json = json!({
        "asset": { "version": "2.0" }, "scene": 0, "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0, "children": [1] }, { "translation": [0, 0, 1], "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1, "material": 0 }] }],
        "materials": [{ "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 }, "roughnessFactor": 0.25 } }],
        "textures": [{ "source": 0 }], "images": [{ "bufferView": 2, "mimeType": "image/png" }],
        "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" }, { "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" }],
        "bufferViews": [{ "buffer": 0, "byteLength": 36 }, { "buffer": 0, "byteOffset": 36, "byteLength": 6 }, { "buffer": 0, "byteOffset": 44, "byteLength": png.len() }],
        "buffers": [{ "byteLength": bin.len() }]
    });
    (json, bin)
}

#[test]
fn a_model_is_read_with_its_nodes_materials_and_pictures() {
    let (json, bin) = triangle();
    let (parts, pics) = read(&glb(&json, &bin), 100).unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!((parts[0].mesh.verts.len(), &parts[0].mesh.index[..], parts[0].rough, parts[0].metal), (3, &[0, 1, 2][..], 0.25, 1.0));
    // The child is moved with its node, and faces the way its corners go round.
    assert_eq!(parts[1].mesh.verts[1][..6], [2.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
    assert_eq!((parts[0].pics[0], pics[0].as_ref().map(|p| p.data.clone())), (Some(0), Some(vec![255, 0, 0, 255])));
    // As many triangles as there may be, and one more.
    assert!(read(&glb(&json, &bin), 2).is_ok());
    assert!(read(&glb(&json, &bin), 1).err().unwrap().contains("than there is room for"));
}

#[test]
fn a_hostile_model_is_refused() {
    let (good, bin) = triangle();
    let huge = json!(u64::MAX);
    let cases: Vec<(&str, Value)> = vec![
        ("/nodes/1/children", json!([0])),
        ("/nodes/0/children", json!([0])),
        ("/nodes/0/children", json!([7])),
        ("/nodes/0/children", json!([1, 1, 1, "x"])),
        ("/nodes/0/matrix", json!([1e300, 0, 0, 0, 0, 1e300, 0, 0, 0, 0, 1e300, 0, 0, 0, 0, 1])),
        ("/nodes/1/translation", json!([1e9, 0, 0])),
        ("/nodes/1/mesh", json!(3)),
        ("/scenes/0/nodes", json!([99])),
        ("/scenes/0/nodes", json!([])),
        ("/scenes", json!(null)),
        ("/accessors/0/count", huge.clone()),
        ("/accessors/0/count", json!(4)),
        ("/accessors/0/count", json!(0)),
        ("/accessors/0/byteOffset", huge.clone()),
        ("/accessors/0/type", json!("MAT4")),
        ("/accessors/0/componentType", json!(1)),
        ("/accessors/0/sparse", json!({})),
        ("/accessors/1/count", json!(2)),
        ("/accessors/1/count", huge.clone()),
        ("/accessors/1/componentType", json!(5125)),
        ("/accessors/1/type", json!("VEC3")),
        ("/bufferViews/0/byteStride", huge.clone()),
        ("/bufferViews/0/byteStride", json!(0)),
        ("/bufferViews/0/byteLength", huge.clone()),
        ("/bufferViews/0/byteOffset", huge.clone()),
        ("/bufferViews/2/byteLength", json!(20)),
        ("/bufferViews/2/byteOffset", json!(0)),
        ("/bufferViews/0/buffer", json!(1)),
        ("/meshes/0/primitives", json!("none")),
        ("/meshes/0/primitives/0/mode", json!(1)),
        ("/meshes/0/primitives/0/attributes", json!({})),
        ("/extensionsRequired", json!(["KHR_draco_mesh_compression"])),
    ];
    for (at, value) in cases {
        let mut json = good.clone();
        let (parent, name) = at.rsplit_once('/').unwrap();
        match json.pointer_mut(parent).unwrap() {
            Value::Array(a) => a[name.parse::<usize>().unwrap()] = value.clone(),
            other => other[name] = value.clone(),
        }
        assert!(read(&glb(&json, &bin), 1000).is_err(), "{at} = {value}");
    }
}

/// Small files that ask for much: each is refused before room is made for it.
#[test]
fn a_model_cannot_ask_for_more_than_its_share() {
    let (good, bin) = triangle();
    // Nodes that each hold the next twice would be 2^40 of them.
    let mut json = good.clone();
    json["nodes"] = (0..41).map(|i| if i < 40 { json!({ "children": [i + 1, i + 1] }) } else { json!({ "mesh": 0 }) }).collect();
    assert!(read(&glb(&json, &bin), MAX_TRIANGLES).is_err());
    // The same long list under many names.
    let corners = 60_000;
    let long = vec![0u8; corners * 12];
    let mut json = good.clone();
    json["accessors"] = json!([{ "bufferView": 0, "componentType": 5126, "count": corners, "type": "VEC3" }]);
    json["bufferViews"] = json!([{ "buffer": 0, "byteLength": long.len() }]);
    json["meshes"] = json!([{ "primitives": vec![json!({ "attributes": { "POSITION": 0 } }); 900] }]);
    json["nodes"] = json!([{ "mesh": 0 }]);
    assert!(read(&glb(&json, &long), MAX_TRIANGLES).is_err());
    // A long list that thousands of nodes name, and normals far longer than there are corners: soon done.
    let began = std::time::Instant::now();
    let mut json = good.clone();
    json["nodes"] = json!([{ "children": vec![1; 9_000] }, { "matrix": vec![1; 1_000_000] }]);
    assert!(read(&glb(&json, &bin), 100).is_err());
    let mut json = good.clone();
    json["accessors"].as_array_mut().unwrap().push(json!({ "bufferView": 3, "componentType": 5120, "count": 5_000_000, "type": "VEC3" }));
    json["bufferViews"].as_array_mut().unwrap().push(json!({ "buffer": 0, "byteLength": 15_000_000 }));
    json["meshes"] = json!([{ "primitives": vec![json!({ "attributes": { "POSITION": 0, "NORMAL": 2, "TEXCOORD_0": 2 }, "indices": 1 }); 400] }]);
    let mut long = bin.clone();
    long.resize(15_000_000, 0);
    assert_eq!(read(&glb(&json, &long), 1_000).unwrap().0.len(), 800);
    // More parts than there may be, each of one triangle.
    json["meshes"] = json!([{ "primitives": vec![json!({ "attributes": { "POSITION": 0 }, "indices": 1 }); 1_001] }]);
    assert!(read(&glb(&json, &bin), MAX_TRIANGLES).is_err());
    assert!(began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
    // Nested deeper than any reader goes.
    let deep = format!("{}{}", "[".repeat(200_000), "]".repeat(200_000));
    let mut file = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
    file.extend((deep.len() as u32).to_le_bytes());
    file.extend(b"JSON");
    file.extend(deep.as_bytes());
    assert!(read(&file, 10).is_err());
    // A picture that says it is far larger than it is: a PNG's size is in its head.
    let mut json = good.clone();
    let mut bomb = bin.clone();
    for (at, side) in [(44 + 16, 8192u32), (44 + 20, 1 << 30)] {
        bomb[at..at + 4].copy_from_slice(&side.to_be_bytes());
    }
    assert!(read(&glb(&json, &bomb), 10).is_err());
    json["images"] = json!([{ "uri": "https://example.com/a.png" }]);
    // A picture that is elsewhere is not fetched: the model is there without it.
    assert!(read(&glb(&json, &bin), 10).unwrap().1[0].is_none());
}

/// Every cut, and thousands of files with bytes changed: refused or read, and never a crash.
#[test]
fn a_broken_model_is_an_error_and_no_crash() {
    let (json, bin) = triangle();
    let good = glb(&json, &bin);
    for n in 0..good.len() {
        let _ = read(&good[..n], 100);
    }
    let mut seed = 1u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize
    };
    for _ in 0..20_000 {
        let mut file = good.clone();
        for _ in 0..1 + next() % 4 {
            let at = next() % file.len();
            // Digits stay digits often enough to get past the reader of the description.
            file[at] = if file[at].is_ascii_digit() && next() % 4 > 0 { b'0' + (next() % 10) as u8 } else { next() as u8 };
        }
        let _ = read(&file, 100);
    }
}

/// An animated PNG of `size` whose first picture says it is one pixel.
fn animated(size: (u32, u32)) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let body = [name, data].concat();
        let crc = !body.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }));
        out.extend(&body);
        out.extend(crc.to_be_bytes());
    };
    let words = |v: &[u32]| v.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
    chunk(b"IHDR", &[words(&[size.0, size.1]), vec![8, 6, 0, 0, 0]].concat());
    chunk(b"acTL", &words(&[1, 0]));
    chunk(b"fcTL", &[words(&[0, 1, 1, 0, 0]), vec![0, 1, 0, 1, 0, 0]].concat());
    // One row of one pixel, stored as it is.
    chunk(b"IDAT", &[0x78, 0x01, 0x01, 5, 0, 0xfa, 0xff, 0, 1, 2, 3, 4, 0, 0x19, 0, 0x0b]);
    chunk(b"IEND", &[]);
    out
}

#[test]
fn a_picture_smaller_than_it_says_is_refused() {
    let (mut json, mut bin) = triangle();
    let png = animated((8192, 1));
    json["bufferViews"][2] = json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": png.len() });
    bin.extend(&png);
    assert!(read(&glb(&json, &bin), 10).is_err());
    assert!(crate::image::decode_png(&png).is_err());
}

/// What many parts, pieces and pictures take is counted for all of the scene.
#[test]
fn a_scene_has_limits_for_all_its_parts_together() {
    let (good, bin) = triangle();
    let model = |json: &Value| {
        let file = Arc::new(glb(json, &bin));
        move |_: &str| Ok(file.clone())
    };
    let of = |n: usize| -> Space { patched(&Space::default(), &json!({ "parts": (0..n).map(|i| (format!("p{i}"), json!({ "model": "m" }))).collect::<serde_json::Map<_, _>>() })).unwrap() };
    // One model in many places is read once: its picture is there once.
    let laid = Laid::new(&of(64), &[], model(&good)).unwrap();
    let pics: Vec<*const glb::Pic> = laid.pieces.values().flatten().filter_map(|p| p.shape.pics[0].as_ref()).map(Arc::as_ptr).collect();
    assert!(pics.len() == 128 && pics.iter().all(|p| *p == pics[0]));
    // Few triangles in very many pieces.
    let mut json = good.clone();
    json["meshes"] = json!([{ "primitives": vec![json!({ "attributes": { "POSITION": 0 }, "indices": 1 }); 100] }]);
    assert!(Laid::new(&of(5), &[], model(&json)).is_ok());
    let said = Laid::new(&of(6), &[], model(&json)).err().unwrap().message;
    assert!(said.contains("1000 pieces"), "{said}");
    // Corners that no triangle uses count too, over all models of a scene.
    let long = vec![0u8; 12 * 100_000];
    let mut json = good.clone();
    json["accessors"] = json!([{ "bufferView": 0, "componentType": 5126, "count": 100_000, "type": "VEC3" }, { "bufferView": 0, "componentType": 5125, "count": 3, "type": "SCALAR" }]);
    json["bufferViews"] = json!([{ "buffer": 0, "byteLength": long.len() }]);
    json["materials"] = json!([]);
    json["images"] = json!([]);
    let file = Arc::new(glb(&json, &long));
    let many = |n: usize| -> Space { patched(&Space::default(), &json!({ "parts": (0..n).map(|i| (format!("p{i}"), json!({ "model": format!("m{i}") }))).collect::<serde_json::Map<_, _>>() })).unwrap() };
    assert!(Laid::new(&many(15), &[], |_| Ok(file.clone())).is_ok());
    assert!(Laid::new(&many(16), &[], |_| Ok(file.clone())).is_err());
    // More keys than a layer may have, in a project nobody checked.
    let keys: Vec<Value> = (0..=crate::contract::MAX_KEYS).map(|i| json!({ "at": i, "value": 1 })).collect();
    let lane: Keyframes = serde_json::from_value(json!({ "property": "scene", "param": "p0.scale", "keys": keys })).unwrap();
    assert!(Laid::new(&of(1), &[lane], model(&good)).err().unwrap().message.contains("at most"));
    // Pictures: as many as there is room for, and one more.
    let mut room = glb::Room::default();
    let pic = glb::Pic { width: 4096, height: 4096, data: Vec::new() };
    assert_eq!((0..8).filter(|_| room.keep(&pic).is_ok()).count(), 4);
}

/// Outlines made to take long, or to go wrong where triangles are cut by ears.
#[test]
fn an_outline_from_a_stranger_is_soon_done() {
    let began = std::time::Instant::now();
    let line = |points: &[[f64; 2]]| points.iter().enumerate().map(|(i, p)| format!("{}{} {}", if i == 0 { "M" } else { "L" }, p[0], p[1])).collect::<String>() + "Z";
    let ring = |n: usize, r: f64, way: f64| (0..n).map(move |i| i as f64 / n as f64 * 360.0 * way).map(move |a| [r * math::cosine(a), r * math::sine(a)]);
    // Once round, and back on itself a little smaller.
    let mut turned: Vec<[f64; 2]> = vec![[10.0, 0.0], [-10.0, 10.0], [-10.0, -10.0], [10.0, 0.0]];
    turned.extend(ring(5_000, 3.0, -1.0));
    // A comb: each level crosses every tooth.
    let comb: Vec<[f64; 2]> = (0..6_000).map(|i| [i as f64, if i % 2 == 0 { i as f64 / 6e3 } else { 1e3 + i as f64 }]).collect();
    // A hole that starts inside and reaches far out.
    let far = [[1.0, 1.0], [20.0, 9.9], [1.0, 2.0], [9.9, 9.9], [1.0, 3.0]];
    let spill = format!("M0 0H10V10H0Z{}", line(&far));
    let same = "M5 5".to_string() + &"L5 5".repeat(3_000) + "Z";
    for d in [line(&turned), line(&comb), spill, same, "M0 0H10H5Z".into(), "M0 0H1V1Z".repeat(1_500), "M0 0L1e308 1e308L-1e308 5Z".into(), "M0 0A1 1 0 0 1 1e-200 0L1 0L1 1Z".into()] {
        let made = patched(&Space::default(), &json!({ "parts": { "a": { "outline": d, "round": 0 } } })).unwrap();
        if let Ok(laid) = Laid::new(&made, &[], none) {
            assert!(laid.pieces["a"][0].shape.mesh.verts.iter().flatten().all(|v| v.is_finite()));
        }
    }
    assert!(began.elapsed().as_secs() < 30, "{:?}", began.elapsed());
    // Nothing to fill is said, and not drawn as a sliver.
    let flat = patched(&Space::default(), &json!({ "parts": { "a": { "outline": "M0 0H10H5Z" } } })).unwrap();
    assert!(Laid::new(&flat, &[], none).err().unwrap().message.contains("encloses no area"));
}

/// How much of the front of an outline is filled, of its box of one by one, and whether the middle is.
fn front(d: &str, round: f64) -> f64 {
    let scene = patched(&Space::default(), &json!({ "parts": { "a": { "outline": d, "round": round } } })).unwrap();
    let laid = Laid::new(&scene, &[], none).unwrap_or_else(|e| panic!("{d}: {e}"));
    let mesh = &laid.pieces["a"][0].shape.mesh;
    let faces = mesh.index.chunks_exact(3).map(|t| [0, 1, 2].map(|k| mesh.verts[t[k] as usize])).filter(|t| t.iter().all(|v| v[5] == 1.0 && v[2] > 0.0999));
    faces.map(|[a, b, c]| (((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])) as f64 / 2.0).abs()).sum()
}

#[test]
fn lines_that_cross_and_thin_strokes_are_filled_as_svg_fills_them() {
    // Two strokes that cross: each is 0.2 wide on every level, and they share a diamond of 0.2 by 0.25.
    let cross = front("M0 0H.2L1 1H.8ZM.8 0H1L.2 1H0Z", 0.0);
    assert!((cross - (0.4 - 0.2 * 0.25 / 2.0)).abs() < 1e-3, "{cross}");
    // A star in one line, its middle filled too: a star's outline has this much of its circle's square.
    let star: String = (0..5).map(|i| i as f64 * 144.0).map(|a| format!("{}{} {}", if a == 0.0 { "M" } else { "L" }, math::sine(a), -math::cosine(a))).collect::<String>() + "Z";
    let wide = 2.0 * math::sine(72.0);
    let whole = 1.122_569_941_4 / (wide * wide);
    assert!((front(&star, 0.0) - whole).abs() < 1e-3, "{} and {whole}", front(&star, 0.0));
    // Drawn the other way round it is the same, and so are two that lie over each other.
    assert!((front("M0 0V10H10V0Z", 0.0) - 1.0).abs() < 1e-3 && (front("M0 0H10V10H0ZM2 2H8V8H2Z", 0.0) - 1.0).abs() < 1e-3);
    // Thinner than two edges, all of it or only a neck between two squares.
    // The bar is 0.02 high, and its two round edges take a part of that.
    let bar = front("M0 0H100V2H0Z", 0.015);
    assert!((0.004..0.02).contains(&bar), "{bar}");
    let neck = front("M0 0H40V19H60V0H100V40H60V21H40V40H0Z", 0.015);
    // Edges of 0.0075 leave two squares of 0.385 and 0.005 of the neck's 0.02, 0.215 long.
    assert!((neck - (2.0 * 0.385 * 0.385 + 0.215 * 0.005)).abs() < 2e-4, "{neck}");
}

fn none(hash: &str) -> Result<Arc<Vec<u8>>> {
    Err(Error::new(Code::NotFound, format!("no {hash}")))
}

#[test]
fn a_change_is_laid_over_what_there_is() {
    let first = patched(&Space::default(), &json!({ "parts": { "cup": { "shape": "ball", "color": "#ffffff", "rough": 0.2 }, "word": { "word": "Hi", "font": "f" } } })).unwrap();
    first.valid().unwrap();
    let blue = patched(&first, &json!({ "parts": { "cup": { "color": "#1d4ed8" } } })).unwrap();
    assert_eq!((blue.parts["cup"].color, blue.parts["cup"].rough, blue.parts.len()), (Some(Rgb([29.0, 78.0, 216.0])), Some(0.2), 2));
    let less = patched(&blue, &json!({ "parts": { "word": null, "cup": { "color": null } } })).unwrap();
    assert_eq!((less.parts.len(), less.parts["cup"].color), (1, None));
    for (change, says) in [
        (json!([1]), "a scene is an object"),
        (json!({ "parts": { "cup": { "colour": "#ffffff" } } }), "part \"cup\": unknown field `colour`"),
        (json!({ "parts": { "cup": { "color": "blue" } } }), "not a colour written #rrggbb"),
        (json!({ "camera": { "zoom": 2 } }), "unknown field `zoom`"),
    ] {
        let said = patched(&first, &change).unwrap_err().message;
        assert!(said.contains(says), "{said}");
    }
    for (change, says) in [
        (json!({ "parts": { "cup": { "word": "a", "font": "f" } } }), "exactly one of model, word"),
        (json!({ "parts": { "cup": { "metal": 2 } } }), "part \"cup\": metal must be from 0 to 1"),
        (json!({ "parts": { "camera": { "shape": "box" } } }), "cannot name a part"),
        (json!({ "camera": { "eye": [1, 1, 1], "at": [1, 1, 1] } }), "the same place"),
        (json!({ "camera": { "fov": 0 } }), "camera.fov must be"),
        (json!({ "parts": { "cup": { "at": [1e9, 0, 0] } } }), "at must be"),
    ] {
        let said = patched(&first, &change).unwrap().valid().unwrap_err().message;
        assert!(said.contains(says), "{said}");
    }
}

#[test]
fn keys_name_a_thing_and_its_value() {
    let mut s = patched(&Space::default(), &json!({ "parts": { "cup": { "shape": "ball" } } })).unwrap();
    s.set("camera.eye", KeyValue::Space([1.0, 2.0, 3.0])).unwrap();
    s.set("cup.color", KeyValue::Color(Rgb([1.0, 2.0, 3.0]))).unwrap();
    assert_eq!((s.camera.eye, s.parts["cup"].color), (Some([1.0, 2.0, 3.0]), Some(Rgb([1.0, 2.0, 3.0]))));
    for (param, value, says) in [
        ("mug.turn", KeyValue::Number(1.0), "no part \"mug\""),
        ("cup.turn", KeyValue::Number(1.0), "three numbers"),
        ("cup.scale", KeyValue::Space([1.0; 3]), "is a number"),
        ("cup.size", KeyValue::Number(1.0), "takes no keys"),
        ("camera", KeyValue::Number(1.0), "takes no keys"),
    ] {
        let said = s.set(param, value).unwrap_err().message;
        assert!(said.contains(says), "{param}: {said}");
    }
}

#[test]
fn shapes_stand_on_the_ground_and_face_outwards() {
    let scene = json!({ "parts": {
        "box": { "shape": "box", "size": [2, 1, 0.5], "corner": 0.2 }, "ball": { "shape": "ball", "size": [1, 2, 1] }, "can": { "shape": "cylinder", "size": [1, 1.5, 1] },
        "cup": { "profile": [[0, 0], [0.5, 0], [0.5, 1], [0.4, 1], [0.4, 0.1], [0, 0.1]] },
        // A square with a square hole, which goes round the other way.
        "ring": { "outline": "M0 0H10V10H0ZM3 3V7H7V3Z", "depth": 0.3, "round": 0 }
    } });
    let laid = Laid::new(&patched(&Space::default(), &scene).unwrap(), &[], none).unwrap();
    for (name, high) in [("box", 1.0), ("ball", 2.0), ("can", 1.5), ("cup", 1.0), ("ring", 1.0)] {
        let p = &laid.pieces[name][0];
        let (lo, hi) = (point(p.place, p.low), point(p.place, p.high));
        assert!(lo[1].abs() < 1e-5 && (hi[1] - high).abs() < 1e-4 && (lo[0] + hi[0]).abs() < 1e-5, "{name}: {lo:?} {hi:?}");
        // Of a closed thing, the volume under its triangles is that inside when they face out.
        let mesh = &p.shape.mesh;
        assert!(mesh.verts.iter().flatten().all(|v| v.is_finite()), "{name}");
        let (mut out, mut all) = (0, 0);
        for t in mesh.index.chunks_exact(3) {
            let v = |k: usize| mesh.verts[t[k] as usize];
            let n: V3 = std::array::from_fn(|i| (0..3).map(|k| v(k)[3 + i] as f64).sum());
            let at = |k: usize| -> V3 { std::array::from_fn(|i| v(k)[i] as f64) };
            let face = math::cross(sub(at(1), at(0)), sub(at(2), at(0)));
            // Whichever way a triangle goes round, what it faces stands on it and does not lie in it.
            // Where a profile meets its axis some have no area.
            if dot(face, face) > 1e-14 {
                all += 1;
                out += (dot(unit(face), unit(n)).abs() > 0.5) as usize;
            }
        }
        assert!(all > 0 && out * 100 > all * 98, "{name}: {out} of {all}");
    }
    // The hole is one: no corner of the front lies in the middle, and its area is that of the square less it.
    let ring = &laid.pieces["ring"][0].shape.mesh;
    // Each piece laps over the next by a hair.
    let front: f64 = ring.index.chunks_exact(3).map(|t| [0, 1, 2].map(|k| ring.verts[t[k] as usize])).filter(|t| t.iter().all(|v| v[5] == 1.0 && v[2] > 0.1499)).map(|[a, b, c]| (((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])) as f64 / 2.0).abs()).sum();
    assert!((front - 0.84).abs() < 1e-3, "{front}");
}

#[test]
fn a_picture_lies_on_the_outside_of_what_is_round() {
    let cup = [[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.4, 1.0], [0.4, 0.1], [0.0, 0.1]];
    let down: Vec<_> = cup.iter().rev().copied().collect();
    let near = |a: f32, b: f64| (a as f64 - b).abs() < 1e-5;
    for line in [&cup[..], &down] {
        let (front, round) = (mesh::lathe(line, false), mesh::lathe(line, true));
        let mut seen = (0, 0);
        for m in [&front, &round] {
            // A triangle has all of its picture or none.
            assert!(m.index.chunks_exact(3).all(|t| { let n = t.iter().filter(|i| m.verts[**i as usize][6] < -5.0).count(); n == 0 || n == 3 }));
        }
        for v in &front.verts {
            if v[6] < -5.0 { continue; }
            seen.0 += 1;
            assert!(near(v[0].hypot(v[2]), 0.5) && v[2] > -1e-5, "only the outside, and the half in front: {v:?}");
            assert!(near(v[6], 0.5 + v[0] as f64) && near(v[7], 1.0 - v[1] as f64), "as it is seen: {v:?}");
        }
        for v in &round.verts {
            if v[6] < -5.0 { continue; }
            seen.1 += 1;
            assert!(near(v[0].hypot(v[2]), 0.5), "only the outside: {v:?}");
            let turn = (v[6] as f64 - 0.5) * std::f64::consts::TAU;
            assert!(near(v[0], 0.5 * turn.sin()) && near(v[2], 0.5 * turn.cos()) && near(v[7], 1.0 - v[1] as f64), "its middle in front, on to the right: {v:?}");
        }
        assert_eq!(seen, (81 * 2, 81 * 4));
    }
}

#[test]
fn clear_pixels_take_the_colour_beside_them() {
    // Three clear black pixels and a white one, and beside them four clear ones.
    let mut data = vec![0; 4 * 2 * 4];
    data[..4].copy_from_slice(&[255, 255, 255, 128]);
    let p = glb::filled(glb::Pic { width: 4, height: 2, data });
    assert!(p.data.chunks_exact(4).all(|c| c[..3] == [255; 3]), "{:?}", p.data);
    assert_eq!(p.data.chunks_exact(4).map(|c| c[3]).collect::<Vec<_>>(), [128, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn a_colour_multiplied_by_its_alpha_is_found_again() {
    let p = glb::straight(glb::Pic { width: 3, height: 1, data: vec![128, 64, 0, 128, 9, 8, 7, 255, 0, 0, 0, 0] });
    assert_eq!(p.data, [255, 128, 0, 128, 9, 8, 7, 255, 0, 0, 0, 0]);
}

#[test]
fn a_frame_depends_on_its_time_alone() {
    let scene = patched(&Space::default(), &json!({ "parts": { "a": { "shape": "box" } } })).unwrap();
    let key = |at, v| Keyframe { at: Time::int(at), value: KeyValue::Space([0.0, v, 0.0]), ease: KeyEase::Smooth, ..serde_json::from_value(json!({ "at": 0, "value": 0 })).unwrap() };
    let lane = Keyframes { property: Animated::Scene, effect: None, param: Some(serde_json::from_value(json!("a.turn")).unwrap()), keys: vec![key(0, 0.0), key(2, 90.0)] };
    let laid = Laid::new(&scene, &[lane], none).unwrap();
    let at = |t| laid.frame(t, None, crate::svg::IDENTITY, &Default::default()).unwrap();
    // A later key far away moves the light and the camera nobody placed, also where the scene is as it was.
    let away = |far: f64| {
        let key = |at, x| Keyframe { at: Time::int(at), value: KeyValue::Space([x, 0.0, 0.0]), ..serde_json::from_value(json!({ "at": 0, "value": 0 })).unwrap() };
        let lane = Keyframes { property: Animated::Scene, effect: None, param: Some(serde_json::from_value(json!("a.at")).unwrap()), keys: vec![key(0, 0.0), key(4, far)] };
        Laid::new(&scene, &[lane], none).unwrap().frame(Time::ZERO, None, crate::svg::IDENTITY, &Default::default()).unwrap()
    };
    assert_ne!((away(1.0).key, away(1.0).moments[0].eye), (away(50.0).key, away(1.0).moments[0].eye));
    assert_ne!(away(1.0).moments[0].eye, away(50.0).moments[0].eye);
    // A stored key that no edit would take.
    let lane: Keyframes = serde_json::from_value(json!({ "property": "scene", "param": "camera.eye", "keys": [{ "at": 0, "value": [1e308, 1e308, 1e308] }] })).unwrap();
    assert!(Laid::new(&scene, &[lane], none).is_err());
    let half = Time::new(1, 2).unwrap();
    let first = at(half).key;
    at(Time::int(2));
    assert_eq!(first, at(half).key);
    assert_ne!(first, at(Time::int(1)).key);
    // With the shutter open each look has a moment of its own; without keys there is one.
    assert_eq!(laid.frame(half, Some(half), crate::svg::IDENTITY, &Default::default()).unwrap().moments.len(), draw::LOOKS);
    assert_eq!(Laid::new(&scene, &[], none).unwrap().frame(half, Some(half), crate::svg::IDENTITY, &Default::default()).unwrap().moments.len(), 1);
    // The camera that nobody placed sees all of it.
    let canvas = Canvas { width: 1920, height: 1080 };
    let seen = laid.bounds(half, crate::svg::IDENTITY, canvas).unwrap().unwrap();
    assert!(seen.x0 > 0.0 && seen.y0 > 0.0 && seen.x1 < 1920.0 && seen.y1 < 1080.0 && seen.y1 - seen.y0 > 300.0, "{seen:?}");
}

#[test]
fn a_video_shows_the_second_its_start_speed_and_end_say() {
    let t = |n, d| Time::new(n, d).unwrap();
    let video = |more: Value| -> Video {
        let mut all = json!({ "media": "m", "from": 2, "start": 1, "speed": "1/2" });
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(all).unwrap()
    };
    // A file of five seconds, from its second 2: three to play, in six seconds at half speed.
    let end = Time::int(5);
    let at = |v: &Video, s: Time| v.at(s, end).unwrap();
    let held = video(json!({}));
    assert_eq!([at(&held, Time::ZERO), at(&held, Time::int(1)), at(&held, Time::int(3)), at(&held, t(7, 2))], [Time::int(2), Time::int(2), Time::int(3), t(13, 4)]);
    // Past its end it says so, and the file's index gives its last frame for that.
    assert_eq!(at(&held, Time::int(9)), Time::int(6));
    let round = video(json!({ "end": "loop" }));
    assert_eq!([at(&round, Time::int(7)), at(&round, Time::int(9)), at(&round, Time::int(13))], [Time::int(2), Time::int(3), Time::int(2)]);
    // Fractions whose sum has more digits than a time holds.
    let odd = video(json!({ "from": "1/999959", "start": "1/999983", "speed": "999979/999961" }));
    odd.valid().unwrap();
    assert!((at(&odd, t(1, 30)).as_f64() - 1.0 / 30.0).abs() < 1e-5 && at(&odd, Time::int(90_000)).as_f64() > 89_000.0);
    // And one that a time holds, but not once it is counted in the file's ticks.
    let index = crate::media::Index { time_base: Some(t(1, 15_360)), pts: (0..300).map(|i| i * 512).collect(), ..Default::default() };
    let odd = video(json!({ "from": 0, "start": "1/999979", "speed": "999961/999959" }));
    for k in 0..299 {
        let shown = odd.frame(&index, Time::int(k).times(t(1001, 30_000)).unwrap(), Time::int(10)).unwrap();
        assert!((shown - k).abs() <= 1, "{shown} at frame {k}");
    }
    for (more, says) in [(json!({ "speed": 0 }), "video.speed"), (json!({ "speed": 101 }), "video.speed"), (json!({ "from": -1 }), "video.from"), (json!({ "start": "1/3000000" }), "video.start")] {
        let said = video(more).valid().unwrap_err().message;
        assert!(said.contains(says), "{said}");
    }
    let scene = |parts: Value| patched(&Space::default(), &json!({ "parts": parts })).unwrap().valid();
    let v = json!({ "media": "m" });
    assert!(scene(json!({ "a": { "shape": "box", "video": v, "picture": "p" } })).unwrap_err().message.contains("not both"));
    assert!(scene(json!({ "a": { "model": "x", "video": v } })).unwrap_err().message.contains("a thin box"));
    let many: serde_json::Map<String, Value> = (0..5).map(|i| (format!("p{i}"), json!({ "shape": "box", "video": v }))).collect();
    assert!(scene(Value::Object(many)).unwrap_err().message.contains("at most 4 videos"));
}

#[test]
fn a_video_keeps_its_shape_on_a_surface() {
    let scene = patched(&Space::default(), &json!({ "parts": { "tall": { "shape": "box", "size": [0.5, 1, 0.1], "round": 0, "glow": 1, "video": { "media": "m" } } } })).unwrap();
    let laid = Laid::new(&scene, &[], none).unwrap();
    let shown = |frame| BTreeMap::from([("tall".to_string(), Shown { media: "m".into(), frame, picture: Arc::new(glb::Pic { width: 16, height: 9, data: vec![0; 16 * 9 * 4] }) })]);
    let of = |frame| laid.frame(Time::ZERO, None, crate::svg::IDENTITY, &shown(frame)).unwrap();
    let thing = &of(3).moments[0].things[0];
    // All of its height, and of its width what a surface half as wide as high has room for.
    let across: Vec<f32> = thing.shape.mesh.verts.iter().map(|v| v[6]).collect();
    let down: Vec<f32> = thing.shape.mesh.verts.iter().map(|v| v[7]).collect();
    let ends = |v: &[f32]| (v.iter().copied().fold(f32::MAX, f32::min), v.iter().copied().fold(f32::MIN, f32::max));
    let half = 0.5 / (16.0 / 9.0) / 2.0;
    assert!((ends(&across).0 - (0.5 - half)).abs() < 1e-3 && (ends(&across).1 - (0.5 + half)).abs() < 1e-3, "{:?}", ends(&across));
    assert!(ends(&down).0.abs() < 1e-3 && (ends(&down).1 - 1.0).abs() < 1e-3, "{:?}", ends(&down));
    assert!(thing.screen && thing.glow == [1.0; 3]);
    // On what is round it lies as seen from the front, upright and across all of the width.
    let round = patched(&Space::default(), &json!({ "parts": { "can": { "shape": "cylinder" } } })).unwrap();
    let can = Laid::new(&round, &[], none).unwrap().pieces["can"][0].shape.mesh.clone();
    for v in can.verts.iter().filter(|v| v[6] > -5.0) {
        assert!((v[6] - (v[0] + 0.5)).abs() < 1e-3 && (v[7] - (1.0 - v[1])).abs() < 1e-3, "{v:?}");
    }
    // All the way round there is 3.14 times as much room, so here it loses height instead.
    let label = patched(&Space::default(), &json!({ "parts": { "tall": { "shape": "cylinder", "wrap": true, "video": { "media": "m" } } } })).unwrap();
    let label = Laid::new(&label, &[], none).unwrap().frame(Time::ZERO, None, crate::svg::IDENTITY, &shown(0)).unwrap();
    let down: Vec<f32> = label.moments[0].things[0].shape.mesh.verts.iter().filter(|v| v[6] > -5.0).map(|v| v[7]).collect();
    let half = 16.0 / 9.0 / std::f32::consts::PI / 2.0;
    assert!((ends(&down).0 - (0.5 - half)).abs() < 1e-3 && (ends(&down).1 - (0.5 + half)).abs() < 1e-3, "{:?}", ends(&down));
    // Another frame is another picture; without one the surface is dark.
    assert!(of(3).key != of(4).key && of(3).key == of(3).key);
    let dark = laid.frame(Time::ZERO, None, crate::svg::IDENTITY, &BTreeMap::new()).unwrap();
    assert_eq!((dark.moments[0].things[0].base, dark.moments[0].things[0].glow), ([0.0, 0.0, 0.0, 1.0], [0.0; 3]));
}

#[test]
fn single_materials_of_a_model_are_named_and_changed() {
    let (mut json, bin) = triangle();
    json["materials"] = json!([{ "name": "Porcelain", "emissiveFactor": [1, 1, 1] }, { "name": "" }]);
    json["meshes"] = json!([{ "primitives": [
        { "attributes": { "POSITION": 0 }, "indices": 1, "material": 0 },
        { "attributes": { "POSITION": 0 }, "indices": 1, "material": 1 },
        { "attributes": { "POSITION": 0 }, "indices": 1 }] }]);
    let file = Arc::new(glb(&json, &bin));
    assert_eq!(materials(&read(&file, 100).unwrap().0), ["Porcelain", "material-1", "none"]);
    let told = Laid::new(&patched(&Space::default(), &json!({ "parts": { "cup": { "model": "m", "color": "#0000ff" }, "box": { "shape": "box" } } })).unwrap(), &[], |_| Ok(file.clone())).unwrap().parts(|_| None);
    assert_eq!(told.iter().map(|p| (p.id.as_str(), p.materials.keys().map(String::as_str).collect::<Vec<_>>())).collect::<Vec<_>>(), [("cup", vec!["Porcelain", "material-1", "none"])]);
    let own = &told[0].materials["Porcelain"];
    assert!(own.color.unwrap().0.iter().all(|v| (v - 255.0).abs() < 1e-6) && own.glow == Some(1.0) && told[0].materials["material-1"].glow.is_none(), "as the file has them: {own:?}");
    let of = |cup: Value| {
        let scene = patched(&Space::default(), &json!({ "parts": { "cup": cup } }))?;
        Laid::new(&scene, &[], |_| Ok(file.clone()))
    };
    let things = |cup: Value| of(cup).unwrap().frame(Time::ZERO, None, crate::svg::IDENTITY, &BTreeMap::new()).unwrap().moments.remove(0).things;
    let blue = things(json!({ "model": "m", "color": "#ffffff", "rough": 0.9, "materials": { "Porcelain": { "color": "#0000ff", "rough": 0.1, "glow": 0 } } }));
    assert_eq!((blue[0].base, blue[0].rough, blue[0].glow), ([0.0, 0.0, 1.0, 1.0], 0.1, [0.0; 3]));
    // The others go by the part, and without that by the file.
    assert_eq!((blue[1].base, blue[1].rough), ([1.0; 4], 0.9));
    assert_eq!(things(json!({ "model": "m" }))[0].glow, [1.0; 3]);
    let said = of(json!({ "model": "m", "materials": { "Coffee": { "color": "#000000" } } })).err().unwrap().message;
    assert!(said.contains("no material \"Coffee\"; it has [\"Porcelain\", \"material-1\", \"none\"]"), "{said}");
    assert!(of(json!({ "shape": "ball", "materials": { "a": {} } })).err().unwrap().message.contains("those of a model"));
    assert!(of(json!({ "model": "m", "materials": { "none": { "metal": 3 } } })).err().unwrap().message.contains("metal of material"));
}

#[test]
fn a_smaller_picture_has_the_mean_of_every_four_pixels() {
    for (width, height) in (1..=9u32).flat_map(|w| (1..=5u32).map(move |h| (w, h))) {
        let data: Vec<u8> = (0..width * height * 4).map(|i| (i * 37 % 251) as u8).collect();
        // Past its edge it goes on as it ends: a side of one pixel is that pixel twice.
        let at = |x: u32, y: u32, c: u32| data[((y.min(height - 1) * width + x.min(width - 1)) * 4 + c) as usize] as u32;
        let (w, h) = ((width / 2).max(1), (height / 2).max(1));
        let mean = |x: u32, y: u32, c: u32| ((at(2 * x, 2 * y, c) + at(2 * x + 1, 2 * y, c) + at(2 * x, 2 * y + 1, c) + at(2 * x + 1, 2 * y + 1, c) + 2) / 4) as u8;
        let right: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| (0..4).map(move |c| (x, y, c)))).map(|(x, y, c)| mean(x, y, c)).collect();
        let half = glb::Pic { width, height, data: data.clone() }.half();
        assert!((half.width, half.height) == (w, h) && half.data == right, "{width} x {height}");
    }
}

/// A scene whose camera has these keys: seconds, where it stands, and how it comes there.
fn filmed(eyes: &[(f64, V3)], at: V3) -> Laid {
    let scene = patched(&Space::default(), &json!({ "camera": { "at": at }, "parts": { "a": { "shape": "box" } } })).unwrap();
    let keys: Vec<Value> = eyes.iter().map(|(t, eye)| json!({ "at": format!("{}/1000", (t * 1000.0) as i64), "value": eye })).collect();
    let lane: Keyframes = serde_json::from_value(json!({ "property": "scene", "param": "camera.eye", "keys": keys })).unwrap();
    Laid::new(&scene, &[lane], none).unwrap()
}

/// To the right, up and back, as the camera has them at frame `k` of 30 in a second.
fn held(laid: &Laid, k: i64) -> [V3; 3] {
    let frame = laid.frame(Time::new(k, 30).unwrap(), None, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &BTreeMap::new()).unwrap();
    let m = &frame.moments[0];
    let back = unit(sub(m.eye, m.at));
    let (u, v) = math::beside(back, m.up);
    [u, v, back]
}

/// Degrees from one way to hold a camera to another, about whatever axis.
fn apart(a: [V3; 3], b: [V3; 3]) -> f64 {
    let cosine = ((0..3).map(|i| dot(a[i], b[i])).sum::<f64>() - 1.0) / 2.0;
    math::degrees((1.0 - cosine * cosine).max(0.0).sqrt(), cosine)
}

/// The most it turns from one frame to the next beyond what it is turned to look at the same place, and the most
/// it did when up was swapped at 8 degrees from upright.
fn whirl(laid: &Laid, frames: i64) -> (f64, f64) {
    let all: Vec<[V3; 3]> = (0..=frames).map(|k| held(laid, k)).collect();
    let old: Vec<[V3; 3]> = all.iter().map(|h| (math::across(h[2]), h[2])).map(|((u, v), back)| [u, v, back]).collect();
    let most = |of: &[[V3; 3]]| {
        of.windows(2)
            .map(|w| {
                let looks = math::cross(w[0][2], w[1][2]);
                apart(w[0], w[1]) - math::degrees(dot(looks, looks).sqrt(), dot(w[0][2], w[1][2]))
            })
            .fold(0.0, f64::max)
    };
    (most(&all), most(&old))
}

#[test]
fn a_camera_that_comes_to_look_straight_down_does_not_whirl() {
    let round = |n: i64, wide: fn(f64) -> f64| -> Vec<(f64, V3)> { (0..=n).map(|i| i as f64 / n as f64).map(|p| (p * 4.0, [wide(p) * math::sine(p * 720.0), 6.0, wide(p) * math::cosine(p * 720.0)])).collect() };
    let ways: Vec<(&str, Vec<(f64, V3)>)> = vec![
        ("from the front to straight above", vec![(0.0, [0.0, 3.0, 6.0]), (4.0, [0.0, 8.0, 0.0])]),
        ("from the side to straight above, and there it stays", vec![(0.0, [5.0, 3.0, 2.0]), (3.0, [0.0, 8.0, 0.0]), (4.0, [0.0, 8.0, 0.0])]),
        ("from straight above to a slant", vec![(0.0, [0.0, 8.0, 0.0]), (4.0, [-5.0, 3.0, 2.0])]),
        ("over the top", vec![(0.0, [0.0, 5.0, 6.0]), (4.0, [0.0, 5.0, -6.0])]),
        ("over the top, a hair beside the middle", vec![(0.0, [0.01, 5.0, 6.0]), (4.0, [0.01, 5.0, -6.0])]),
        ("over the top, well beside the middle", vec![(0.0, [0.4, 5.0, 6.0]), (4.0, [0.4, 5.0, -6.0])]),
        ("over the top and back again", vec![(0.0, [0.0, 5.0, 6.0]), (2.0, [0.3, 5.0, -4.0]), (4.0, [-0.1, 5.0, 6.0])]),
        ("under it, looking up", vec![(0.0, [0.0, -5.0, 6.0]), (4.0, [0.0, -5.0, -6.0])]),
        ("up, and down to the side", vec![(0.0, [0.0, 3.0, 6.0]), (2.0, [0.0, 8.0, 0.0]), (4.0, [6.0, 3.0, 0.0])]),
        ("in a spiral to the middle", round(64, |p| 3.0 * (1.0 - p))),
        ("round above, in and out of the region", round(64, |p| 0.85 + 0.3 * math::sine(p * 1080.0))),
    ];
    for (name, keys) in ways {
        let laid = filmed(&keys, [0.0; 3]);
        let (now, old) = whirl(&laid, 120);
        println!("{name}: {now:.2} degrees in a frame, {old:.2} before");
        assert!(now < 13.0, "{name}: turns by {now} degrees in one frame");
        assert!(old > 25.0, "{name}: shows nothing, as it was {old} degrees before");
    }
}

#[test]
fn a_camera_away_from_upright_is_held_as_ever() {
    // Never near: the very same numbers, whatever else its way does.
    let laid = filmed(&[(0.0, [0.0, 3.0, 6.0]), (2.0, [5.0, 6.0, 1.0]), (4.0, [-3.0, 0.2, -6.0])], [0.0, 0.5, 0.0]);
    let slab = |t: i64| laid.frame(Time::new(t, 30).unwrap(), None, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &BTreeMap::new()).unwrap();
    for k in 0..=120 {
        let frame = slab(k);
        let m = &frame.moments[0];
        assert_eq!((m.up, math::seen_by(m.eye, m.at, math::beside(unit(sub(m.eye, m.at)), m.up))), ([0.0, 1.0, 0.0], math::looking(m.eye, m.at)));
    }
    // Only ever near, still or moving: as it was too.
    for eyes in [vec![(0.0, [0.0, 8.0, 0.0])], vec![(0.0, [0.2, 8.0, 0.0]), (4.0, [-0.3, 7.0, 0.2])]] {
        let laid = filmed(&eyes, [0.0; 3]);
        for k in 0..=120 {
            let [u, v, back] = held(&laid, k);
            assert_eq!((u, v), math::across(back));
        }
    }
    // Before it comes near and well after, level to the last bit. What went over the top is so upside down.
    let laid = filmed(&[(0.0, [0.0, 5.0, 6.0]), (4.0, [0.1, 5.0, -6.0])], [0.0; 3]);
    for k in 0..=120 {
        let [u, v, back] = held(&laid, k);
        if back[1].abs() <= if back[2] > 0.0 { path::STEEP } else { 0.766 } {
            let (eu, ev) = math::across(back);
            assert_eq!((u, v), if back[2] > 0.0 { (eu, ev) } else { (times(eu, -1.0), times(ev, -1.0)) }, "frame {k}");
        }
    }
}

#[test]
fn a_picture_stands_still_while_the_camera_does() {
    // Up from the front, a wait straight above, and down on some side: level there, whichever it is.
    for (down, up) in [([6.0, 3.0, 0.0], 1.0), ([-6.0, 3.0, 0.0], 1.0), ([6.0, 3.0, -0.01], 1.0), ([5.0, 3.0, 3.0], 1.0), ([0.0, 3.0, 6.0], 1.0), ([0.0, 3.0, -6.0], -1.0)] {
        let laid = filmed(&[(0.0, [0.0, 3.0, 6.0]), (1.0, [0.0, 8.0, 0.0]), (3.0, [0.0, 8.0, 0.0]), (4.0, down)], [0.0; 3]);
        // What was far is at the top, and what comes later changes nothing of that.
        let above = held(&laid, 30);
        assert!(apart(above, [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]]) < 1e-6, "{down:?}: {above:?}");
        for k in 30..=90 {
            assert_eq!(held(&laid, k), above, "{down:?}, frame {k}");
        }
        let (eu, ev) = math::across(unit(down));
        assert_eq!(held(&laid, 120)[..2], [times(eu, up), times(ev, up)], "{down:?}");
        assert!(whirl(&laid, 120).0 < 7.0, "{down:?}");
    }
}

#[test]
fn a_key_far_away_changes_nothing_of_a_quick_move() {
    let over = [(0.0, [0.0, 5.0, 6.0]), (1.0, [0.0, 5.0, -6.0])];
    for last in [1800.0, 100_000.0] {
        let laid = filmed(&[over[0], over[1], (last, [0.0, 5.0, -6.1])], [0.0; 3]);
        assert!(whirl(&laid, 30).0 < 0.01, "a last key at {last} s");
    }
    // Slow for hours, but for the moment it is above.
    let laid = filmed(&[(0.0, [0.0, 5.0, 60_000.0]), (7200.0, [0.0, 5.0, -60_000.0])], [0.0; 3]);
    let near: Vec<_> = (107_940..=108_060).map(|k| held(&laid, k)).collect();
    assert!(near.iter().all(|h| h[0][0] > 0.999), "what is to the right stays there");
}

#[test]
fn a_camera_put_elsewhere_begins_level() {
    // Over the top, then a cut to the front.
    let mut lane = json!({ "property": "scene", "param": "camera.eye", "keys": [
        { "at": 0, "value": [0, 5, 6] }, { "at": 2, "value": [0, 5, -6] }, { "at": "61/30", "value": [0, 5, 6], "ease": "hold" }, { "at": 4, "value": [1, 5, 6] }] });
    let scene = patched(&Space::default(), &json!({ "camera": { "at": [0, 0, 0] }, "parts": { "a": { "shape": "box" } } })).unwrap();
    let made = |lane: &Value| Laid::new(&scene, &[serde_json::from_value(lane.clone()).unwrap()], none).unwrap();
    let laid = made(&lane);
    assert!(held(&laid, 59)[1][1] < 0.0 && held(&laid, 61)[1][1] > 0.0 && held(&laid, 120)[1][1] > 0.0);
    // Roll turns the picture to the right, and takes keys: down on the far side the right way up.
    lane["keys"] = json!([{ "at": 0, "value": [0, 5, 6] }, { "at": 4, "value": [0, 5, -6] }]);
    let roll = json!({ "property": "scene", "param": "camera.roll", "keys": [{ "at": 0, "value": 0 }, { "at": 4, "value": 180 }] });
    let laid = Laid::new(&scene, &[serde_json::from_value(lane).unwrap(), serde_json::from_value(roll).unwrap()], none).unwrap();
    assert!(held(&laid, 0)[1][1] > 0.0 && held(&laid, 120)[1][1] > 0.6);
    assert!(whirl(&laid, 120).0 < 3.0);
    let [u, ..] = { let mut s = scene.clone(); s.camera.eye = Some([0.0, 0.0, 6.0]); s.camera.roll = 90.0; held(&Laid::new(&s, &[], none).unwrap(), 0) };
    // What was up is to the right now.
    assert!((u[1] - 1.0).abs() < 1e-9, "{u:?}");
}

#[test]
fn a_camera_left_upside_down_is_found() {
    let scene = |camera: Value| patched(&Space::default(), &json!({ "camera": camera, "parts": { "a": { "shape": "box" } } })).unwrap();
    let lane = |what: &str, keys: Value| -> Keyframes { serde_json::from_value(json!({ "property": "scene", "param": format!("camera.{what}"), "keys": keys })).unwrap() };
    let over = || lane("eye", json!([{ "at": 0, "value": [0, 5, 6] }, { "at": 4, "value": [0, 5, -6] }]));
    let still = scene(json!({ "at": [0, 0, 0] }));
    let from = |scene: &Space, lanes: &[Keyframes], lasts| upside_down(scene, lanes, lasts, none).map(Time::as_f64);
    // Past the middle, at 2 s, by 8 degrees.
    let first = from(&still, &[over()], None).unwrap();
    assert!((2.2..2.3).contains(&first), "{first}");
    assert_eq!(from(&still, &[over()], Some(Time::int(10))), Some(first));
    // Also when it looks at the middle of what is there, which nobody gave.
    assert!((2.0..2.6).contains(&from(&scene(json!({})), &[over()], None).unwrap()));
    // The layer is gone by then; a roll rights it, still or with keys, also late; a cut ends it, but it was there.
    assert_eq!(from(&still, &[over()], Some(Time::int(2))), None);
    assert_eq!(from(&scene(json!({ "at": [0, 0, 0], "roll": 180 })), &[over()], None), None);
    for (a, b) in [(0, 4), (3, 6)] {
        assert_eq!(from(&still, &[over(), lane("roll", json!([{ "at": a, "value": 0 }, { "at": b, "value": 180 }]))], None), None);
    }
    assert_eq!(from(&still, &[over(), lane("roll", json!([{ "at": 0, "value": 0 }, { "at": 4, "value": 20 }]))], None), Some(first));
    let back = lane("eye", json!([{ "at": 0, "value": [0, 5, 6] }, { "at": 4, "value": [0, 5, -6] }, { "at": 8, "value": [0, 5, 6] }]));
    assert_eq!(from(&still, &[back], None), Some(first));
    // To straight above and no farther, and never near.
    for to in [[0, 8, 0], [5, 2, 0]] {
        assert_eq!(from(&still, &[lane("eye", json!([{ "at": 0, "value": [0, 5, 6] }, { "at": 4, "value": to }]))], None), None);
    }
    assert_eq!(from(&still, &[], None), None);
}

#[test]
fn an_angle_comes_back_from_its_sine_and_cosine() {
    for k in -1799..=1800 {
        let a = k as f64 / 10.0;
        assert!((math::degrees(math::sine(a) * 3.0, math::cosine(a) * 3.0) - a).abs() < 1e-9, "{a}");
    }
    assert_eq!(math::degrees(0.0, 0.0), 0.0);
}
