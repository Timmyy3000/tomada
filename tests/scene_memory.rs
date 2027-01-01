//! What 3D scenes take in memory: what is shown and what comes next, not all there is in the film. And the pictures of
//! their models are the same however often they were let go and fetched again.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{AssetKind, Op, Time, Workspace};

const P: &str = "film.toma";

/// What is unpacked is kept for the whole process, and so is counted for all of it: one test at a time.
static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Studio {
    root: PathBuf,
    head: i64,
    ws: Workspace,
}

impl Studio {
    fn new(name: &str) -> Studio {
        let root = std::env::temp_dir().join(format!("tomada-scene-memory-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut ws = Workspace::without_cache(&root).unwrap();
        ws.project_create_timeline(P, 160, 90, Time::int(10), None).unwrap();
        Studio { root, head: 0, ws }
    }

    fn edit(&mut self, ops: Value) {
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        self.head = self.ws.edit_apply(P, self.head, &ops, None, None).unwrap().revision;
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A flat square with four pictures of `side` pixels: its colours, how rough it is, its bumps and its glow.
fn model(seed: u32, side: u32) -> Vec<u8> {
    let picture = |n: u32| {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, side, side);
        e.set_color(png::ColorType::Rgb);
        let mut w = e.write_header().unwrap();
        // A large one is plainer, or it would be too much for a project.
        let square = if side > 4096 { 128 } else { 8 };
        let data: Vec<u8> = (0..side * side).flat_map(|i| [(i % side / square * (seed + 1) + n * 40) as u8, (i / side / square * (n + 2)) as u8, (seed * 50 + n * 30) as u8]).collect();
        w.write_image_data(&data).unwrap();
        w.finish().unwrap();
        out
    };
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut add = |bytes: Vec<u8>| {
        bin.resize(bin.len().next_multiple_of(4), 0);
        views.push(json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len() }));
        bin.extend(bytes);
    };
    let floats = |all: &[f32]| all.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    add(floats(&[-1., 0., 0., 1., 0., 0., 1., 2., 0., -1., 2., 0.]));
    add(floats(&[0., 1., 1., 1., 1., 0., 0., 0.]));
    add([0u16, 1, 2, 0, 2, 3].iter().flat_map(|v| v.to_le_bytes()).collect());
    (0..4).for_each(|n| add(picture(n)));
    bin.resize(bin.len().next_multiple_of(4), 0);
    let json = json!({
        "asset": { "version": "2.0" }, "scene": 0, "scenes": [{ "nodes": [0] }], "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "TEXCOORD_0": 1 }, "indices": 2, "material": 0 }] }],
        "materials": [{ "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 }, "metallicRoughnessTexture": { "index": 1 } }, "normalTexture": { "index": 2 }, "emissiveTexture": { "index": 3 }, "emissiveFactor": [0.3, 0.3, 0.3] }],
        "textures": (0..4).map(|n| json!({ "source": n })).collect::<Vec<_>>(), "images": (3..7).map(|n| json!({ "bufferView": n, "mimeType": "image/png" })).collect::<Vec<_>>(),
        "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3" }, { "bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC2" }, { "bufferView": 2, "componentType": 5123, "count": 6, "type": "SCALAR" }],
        "bufferViews": views, "buffers": [{ "byteLength": bin.len() }]
    });
    let mut text = serde_json::to_vec(&json).unwrap();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut out: Vec<u8> = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend((28 + text.len() as u32 + bin.len() as u32).to_le_bytes());
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(&text);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(&bin);
    out
}

const SIDE: u32 = 2048;
const SCENES: usize = 10;
/// What one model's pictures take unpacked.
const PICTURES: usize = 4 * (SIDE * SIDE * 4) as usize;

/// One scene a second, each with a model of its own, and one more with the first model again.
fn film(name: &str) -> Studio {
    film_of(name, SIDE)
}

fn film_of(name: &str, side: u32) -> Studio {
    let mut s = Studio::new(name);
    let mut hashes = Vec::new();
    for i in 0..SCENES {
        std::fs::write(s.root.join(format!("m{i}.glb")), model(i as u32, side)).unwrap();
        hashes.push(s.ws.asset_import(P, &format!("m{i}.glb"), AssetKind::Model).unwrap().hash);
    }
    hashes.push(hashes[0].clone());
    // The camera is so near that the pictures are needed as large as they are.
    let camera = json!({ "eye": [0, 0.5, 0.4], "at": [0, 0.5, 0] });
    for (i, hash) in hashes.iter().enumerate() {
        s.edit(json!([{ "op": "set_scene", "layer": format!("s{i}"), "scene": { "camera": camera, "parts": { "thing": { "model": hash } }, "ground": { "kind": "none" } } },
            { "op": "set_layer", "layer": format!("s{i}"), "start": i, "duration": 1 }]));
    }
    s
}

#[cfg(target_os = "linux")]
fn resident() -> usize {
    let said = std::fs::read_to_string("/proc/self/status").unwrap();
    said.lines().find_map(|l| l.strip_prefix("VmRSS:")).unwrap().trim().trim_end_matches(" kB").parse::<usize>().unwrap() << 10
}

/// Waits until the pictures of the next scene are unpacked beside those of the one that is shown.
fn both_unpacked(ws: &Workspace) {
    let begun = std::time::Instant::now();
    while ws.scene_pictures_held() < 2 * PICTURES {
        assert!(begun.elapsed().as_secs() < 60, "{}", ws.scene_pictures_held());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_film_of_many_scenes_takes_the_memory_of_those_near() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film("near");
    // Nothing of a test before this one in the same process.
    tomada::solid::shelf::clear();
    // An engine that has only just opened it, with the card at work.
    s.ws = Workspace::without_cache(&s.root).unwrap();
    #[cfg(target_os = "linux")]
    let before = resident();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    let look = |ws: &mut Workspace, i: usize| ws.live_frame(&film, i as i64 * 10 + 3, (160, 90)).unwrap();
    let first = look(&mut s.ws, 0);
    let share = s.ws.scene_pictures_share();
    assert!((PICTURES..=256 << 20).contains(&share), "{share}");
    // Once the next is unpacked too: what that takes for a moment isn't what stays.
    both_unpacked(&s.ws);
    #[cfg(target_os = "linux")]
    {
        // What the card is given lies in this memory too, where a processor stands in for one: as much and a third.
        let held = resident().saturating_sub(before);
        eprintln!("{} MB for one scene of {} MB", held >> 20, PICTURES >> 20);
        // Its own, those of the next, as much for the card on both ways there, and the renderer. The pictures of all
        // ten alone would be more than this.
        assert!(held < SCENES * PICTURES * 8 / 10, "{} MB for one scene of {} MB", held >> 20, PICTURES >> 20);
    }
    // Its own and those of the next.
    assert_eq!(s.ws.scene_pictures_held(), 2 * PICTURES);
    // The model of the first comes again in the last: the same picture of it, however much was let go meanwhile.
    let all: Vec<_> = (0..=SCENES).map(|i| look(&mut s.ws, i)).collect();
    assert!(all[0] == first && all[SCENES] == first);
    assert!((1..SCENES).all(|i| all[i] != all[i - 1]));
    assert!(s.ws.scene_pictures_held() <= share, "{}", s.ws.scene_pictures_held());
    // At rest nothing of them stays unpacked, and after it they are as they were.
    s.ws.live_rest();
    assert_eq!(s.ws.scene_pictures_held(), 0);
    assert!((0..=SCENES).rev().all(|i| look(&mut s.ws, i) == all[i]));
    // An ordinary engine draws them alike, and keeps no more.
    let mut other = Workspace::without_cache(&s.root).unwrap();
    let plain: Vec<_> = (0..=SCENES).map(|i| other.render_frame_pixels(P, None, i as i64 * 10 + 3).unwrap().1).collect();
    assert!(plain[0] == plain[SCENES] && (1..SCENES).all(|i| plain[i] != plain[i - 1]));
    assert!(other.render_frame_pixels_clean(P, None, 23).unwrap().1 == plain[2]);
}

/// Seen from afar the same models take a small part of that.
#[test]
fn pictures_that_are_seen_small_take_little() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Studio::new("small");
    one(&mut s, &model(6, SIDE));
    s.ws = Workspace::without_cache(&s.root).unwrap();
    s.ws.live_rest();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.live_frame(&film, 3, (160, 90)).unwrap();
    let held = s.ws.scene_pictures_held();
    assert!(held > 0 && held <= PICTURES / 64, "{held} of {PICTURES}");
}

/// A film without scenes that is opened next, or has lost its last one, has their share for its clips.
#[test]
fn a_film_without_scenes_has_nothing_unpacked_for_them() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Studio::new("without");
    one(&mut s, &model(4, 512));
    s.ws.project_create_timeline("plain.toma", 160, 90, Time::int(10), None).unwrap();
    s.ws.live_rest();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let unpacked = |s: &mut Studio| {
        let film = s.ws.live_film(P, None).unwrap();
        s.ws.live_frame(&film, 3, (160, 90)).unwrap();
        assert!(s.ws.scene_pictures_held() > 0 && s.ws.scene_pictures_share() > 0);
    };
    unpacked(&mut s);
    s.ws.live_film("plain.toma", None).unwrap();
    assert_eq!((s.ws.scene_pictures_held(), s.ws.scene_pictures_share()), (0, 0));
    s.ws.live_rest();
    unpacked(&mut s);
    s.edit(json!([{ "op": "remove_layer", "id": "s" }]));
    s.ws.live_film(P, None).unwrap();
    assert_eq!((s.ws.scene_pictures_held(), s.ws.scene_pictures_share()), (0, 0));
}

/// The scene that comes next is unpacked before it is there.
#[test]
fn the_next_scene_is_ready_when_it_comes() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film("next");
    s.ws = Workspace::without_cache(&s.root).unwrap();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.live_frame(&film, 3, (160, 90)).unwrap();
    both_unpacked(&s.ws);
}

/// A scene of one model, and a frame of it.
fn one(s: &mut Studio, file: &[u8]) -> Vec<u8> {
    std::fs::write(s.root.join("one.glb"), file).unwrap();
    let hash = s.ws.asset_import(P, "one.glb", AssetKind::Model).unwrap().hash;
    s.edit(json!([{ "op": "set_scene", "layer": "s", "scene": { "parts": { "thing": { "model": hash } }, "ground": { "kind": "none" } } }, { "op": "set_layer", "layer": "s", "start": 0, "duration": 1 }]));
    s.ws.render_frame_pixels(P, None, 3).unwrap().1
}

/// Its pictures are read from the project again, and that can have another name by then, or be another one of that name.
#[test]
fn a_project_that_was_renamed_or_replaced_still_shows_its_scenes() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Studio::new("moved");
    let small = model(1, 64);
    let seen = one(&mut s, &small);
    let away = |ws: &mut Workspace| {
        // Off the shelf and off the card.
        ws.live_rest();
    };
    std::fs::rename(s.root.join(P), s.root.join("other.toma")).unwrap();
    away(&mut s.ws);
    assert!(s.ws.render_frame_pixels("other.toma", None, 3).unwrap().1 == seen);
    // Another project where the first was, whose model is another file with the same pictures.
    s.ws.project_create_timeline(P, 160, 90, Time::int(10), None).unwrap();
    s.head = 0;
    let mut file = small.clone();
    let name = file.windows(5).position(|w| w == b"asset").unwrap();
    // One space more in its description, which is padded with some.
    let end = 20 + u32::from_le_bytes(file[12..16].try_into().unwrap()) as usize;
    if file[end - 1] == b' ' {
        file.copy_within(name - 1..end - 1, name);
        file[name - 1] = b' ';
    } else {
        let long = u32::from_le_bytes(file[12..16].try_into().unwrap()) + 4;
        file[12..16].copy_from_slice(&long.to_le_bytes());
        file.splice(end..end, *b"    ");
        let all = file.len() as u32;
        file[8..12].copy_from_slice(&all.to_le_bytes());
    }
    assert!(file != small);
    let again = one(&mut s, &file);
    assert!(again == seen);
    away(&mut s.ws);
    std::fs::remove_file(s.root.join("other.toma")).unwrap();
    assert!(s.ws.render_frame_pixels(P, None, 3).unwrap().1 == seen);
}

/// A stranger's project can hold a model with a picture that begins well and is broken: an error, and the card goes on.
#[test]
fn a_picture_that_cannot_be_read_is_an_error_and_no_more() {
    use sha2::{Digest, Sha256};
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Studio::new("broken");
    let seen = one(&mut s, &model(2, 64));
    let mut broken = model(3, 64);
    let data = broken.windows(4).position(|w| w == b"IDAT").unwrap();
    broken[data + 8..data + 24].fill(0xff);
    let (was, now) = (Sha256::digest(model(2, 64)), Sha256::digest(&broken));
    let hex = |h: &[u8]| h.iter().map(|b| format!("{b:02x}")).collect::<String>();
    std::fs::copy(s.root.join(P), s.root.join("bad.toma")).unwrap();
    let db = rusqlite::Connection::open(s.root.join("bad.toma")).unwrap();
    db.execute("INSERT INTO assets VALUES (?1, 'model', 'bad.glb', ?2, NULL, NULL)", rusqlite::params![hex(&now), broken]).unwrap();
    // As an edit of theirs would name it. What a state is called is worked out from what is in it.
    drop(db);
    let scene = json!({ "op": "set_scene", "layer": "s", "scene": { "parts": { "thing": { "model": hex(&now) } } } });
    let ops: Vec<Op> = serde_json::from_value(json!([scene])).unwrap();
    s.ws.edit_apply("bad.toma", s.head, &ops, None, None).unwrap();
    let e = s.ws.render_frame_pixels("bad.toma", None, 3).unwrap_err();
    assert!(e.message.contains("a picture of a 3D scene cannot be read"), "{e:?}");
    assert!(s.ws.render_frame_pixels(P, None, 3).unwrap().1 == seen, "{}", hex(&was));
}

/// On Windows a live preview goes on from a copy of the project in memory: the pictures of its scenes come from the file.
#[test]
fn a_film_that_goes_on_from_memory_still_shows_its_scenes() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Studio::new("copied");
    one(&mut s, &model(5, 256));
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let mut film = s.ws.live_film(P, None).unwrap();
    let seen = s.ws.live_frame(&film, 3, (160, 90)).unwrap();
    film.let_go_anyway();
    assert!(!film.holds_file());
    s.ws.live_rest();
    assert!(s.ws.live_frame(&film, 3, (160, 90)).unwrap() == seen);
    // Laid out from the copy too, by an engine that has not seen the file.
    let mut other = Workspace::without_cache(&s.root).unwrap();
    other.watch_live();
    other.live_limit(1 << 30);
    let mut film = other.live_film(P, None).unwrap();
    film.let_go_anyway();
    assert!(other.live_frame(&film, 3, (160, 90)).unwrap() == seen);
}

/// Rested once, every scene that has room on the card is there: a jump to one, or back, unpacks nothing.
#[test]
fn a_jump_to_a_scene_unpacks_nothing_once_the_preview_has_rested() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film_of("jumps", 512);
    s.ws = Workspace::without_cache(&s.root).unwrap();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    let look = |ws: &mut Workspace, i: usize| ws.live_frame(&film, i as i64 * 10 + 3, (160, 90)).unwrap();
    let first = look(&mut s.ws, 0);
    // Given up before it began, on the way, and then not.
    let one = s.ws.scenes_on_card();
    s.ws.live_scenes(&film, 3, || true).unwrap();
    assert_eq!(s.ws.scenes_on_card(), one);
    // It is asked again and again while the pictures are unpacked, and while the card takes them.
    assert!(s.ws.live_prepare(&film, || false));
    // The next is unpacked by now, so that it isn't counted.
    let begun = std::time::Instant::now();
    while s.ws.scene_pictures_held() < 2 * 4 * 512 * 512 * 4 {
        assert!(begun.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let before = tomada::solid::shelf::count();
    s.ws.live_scenes(&film, 3, || tomada::solid::shelf::count() >= before + 3 * 4).unwrap();
    let some = s.ws.scenes_on_card();
    // Of three more with four pictures each two are there, and perhaps the last.
    assert!((4 * one..=5 * one).contains(&some), "{one} {some}");
    s.ws.live_scenes(&film, 3, || false).unwrap();
    // Until what was being unpacked beside it is done.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let unpacked = tomada::solid::shelf::count();
    let all: Vec<_> = [7, 0, 5, 2, 9, 0, 7].map(|i| look(&mut s.ws, i)).into();
    assert!(all[1] == first && all[5] == first && all[0] == all[6] && all[0] != first);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(tomada::solid::shelf::count(), unpacked, "pictures unpacked again");
    // Drawn from what lay ready it is the picture it is without.
    let mut other = Workspace::without_cache(&s.root).unwrap();
    other.watch_live();
    other.live_limit(1 << 30);
    let film = other.live_film(P, None).unwrap();
    assert!(other.live_frame(&film, 73, (160, 90)).unwrap() == all[0]);
}

/// Looks at frame `frame`, and has the other scenes made ready from there.
fn rested(ws: &mut Workspace, film: &tomada::Film, frame: i64) -> Vec<u8> {
    let seen = ws.live_frame(film, frame, (160, 90)).unwrap();
    ws.live_scenes(film, frame, || false).unwrap();
    seen.to_vec()
}

/// What is not on screen has a limit on the card, 256 MB where a processor stands in for one: the nearest are there, also
/// after a jump, one that is too large holds up none behind it, and what no scene has any more goes.
#[test]
fn the_nearest_scenes_are_ready_and_the_limit_holds() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film("limit");
    s.ws = Workspace::without_cache(&s.root).unwrap();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    let mib = |s: &Studio| s.ws.scenes_on_card() >> 20;
    // Two of 85 MB fit, with their shapes no third.
    rested(&mut s.ws, &film, 3);
    assert!((160..=256).contains(&mib(&s)), "{}", mib(&s));
    // So many drawings later what was seen first counts as old, and the scenes round the new place take its room.
    for k in 0..20 {
        s.ws.live_frame(&film, 70 + k % 9, (160, 90)).unwrap();
    }
    rested(&mut s.ws, &film, 79);
    assert!((160..=256).contains(&mib(&s)), "{}", mib(&s));
    let settled = |unpacked: u64| {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let now = tomada::solid::shelf::count();
        now - unpacked
    };
    settled(0);
    let unpacked = tomada::solid::shelf::count();
    s.ws.live_rest();
    assert_eq!(s.ws.scenes_on_card(), 0, "the window is covered: nothing stays");
    rested(&mut s.ws, &film, 79);
    assert!(settled(unpacked) > 0 && mib(&s) <= 256);

    // A small scene behind one that has no room is ready all the same.
    let small = model(77, 64);
    std::fs::write(s.root.join("small.glb"), &small).unwrap();
    let hash = s.ws.asset_import(P, "small.glb", AssetKind::Model).unwrap().hash;
    s.edit(json!([{ "op": "set_scene", "layer": "s9", "scene": { "parts": { "thing": { "model": hash } } } }]));
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.live_rest();
    rested(&mut s.ws, &film, 3);
    settled(0);
    let unpacked = tomada::solid::shelf::count();
    s.ws.live_frame(&film, 93, (160, 90)).unwrap();
    // Nor for the next, which shows the model of the first.
    assert!(settled(unpacked) == 0 && mib(&s) <= 256);

    // The scenes go, and with them all of theirs but what was drawn.
    s.edit(json!((0..=SCENES).filter(|i| *i != 9).map(|i| json!({ "op": "remove_layer", "id": format!("s{i}") })).collect::<Vec<_>>()));
    let film = s.ws.live_film(P, None).unwrap();
    rested(&mut s.ws, &film, 93);
    assert_eq!(mib(&s), 0, "only the small one is left");
    assert!(s.ws.scenes_on_card() > 0);
    // And with the last one all of it, also where it is another film that has none.
    s.edit(json!([{ "op": "remove_layer", "id": "s9" }, { "op": "add_text", "id": "t", "text": "Words", "font": "DM Sans", "size_px": 20, "x": 9, "y": 40, "start": 0, "duration": 10 }]));
    let film = s.ws.live_film(P, None).unwrap();
    rested(&mut s.ws, &film, 93);
    assert_eq!(s.ws.scenes_on_card(), 0);
}

/// Nobody asked for scenes to be made ready: a card without room for them goes on as before, and is not asked again.
#[test]
fn a_card_without_room_for_more_goes_on() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film_of("full", 256);
    s.ws = Workspace::without_cache(&s.root).unwrap();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    let seen = s.ws.live_frame(&film, 3, (160, 90)).unwrap();
    s.ws.fail_scenes(tomada::render::GpuFault::Memory);
    assert!(s.ws.live_scenes(&film, 3, || false).is_err());
    assert!(!s.ws.renderer_there(), "work it was given may be half done");
    assert!(s.ws.live_frame(&film, 4, (160, 90)).unwrap() == seen);
    let one = s.ws.scenes_on_card();
    s.ws.live_scenes(&film, 4, || false).unwrap();
    assert_eq!(s.ws.scenes_on_card(), one, "asked again");
    assert!(!tomada::solid::draw::is_short(), "what was drawn lately is kept as before");
    // One that is lost over it is told, and the next picture comes from a new start.
    let mut other = Workspace::without_cache(&s.root).unwrap();
    other.watch_live();
    other.live_limit(1 << 30);
    let film = other.live_film(P, None).unwrap();
    assert!(other.live_frame(&film, 3, (160, 90)).unwrap() == seen);
    other.fail_scenes(tomada::render::GpuFault::Lost);
    assert!(other.live_scenes(&film, 3, || false).is_err());
    assert!(other.live_frame(&film, 4, (160, 90)).unwrap() == seen);
    other.live_scenes(&film, 4, || false).unwrap();
    // And one that is full with the next picture is so for the scenes that lie ready: they go, and the rest is as before.
    let mut third = Workspace::without_cache(&s.root).unwrap();
    third.watch_live();
    third.live_limit(1 << 30);
    let film = third.live_film(P, None).unwrap();
    rested(&mut third, &film, 3);
    assert!(third.scenes_on_card() > one);
    third.fail_scenes(tomada::render::GpuFault::Memory);
    assert!(third.live_frame(&film, 4, (160, 90)).is_err());
    assert!(third.live_frame(&film, 4, (160, 90)).unwrap() == seen);
    third.live_scenes(&film, 4, || false).unwrap();
    assert_eq!(third.scenes_on_card(), one);
    assert!(!tomada::solid::draw::is_short());
}

/// Where no scene shows for a while, no more stays than for later, however much was drawn lately.
#[test]
fn a_picture_without_a_scene_leaves_no_more_than_the_limit() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film("trimmed");
    s.edit(json!([{ "op": "remove_layer", "id": "s4" }, { "op": "add_text", "id": "t", "text": "Words", "font": "DM Sans", "size_px": 20, "x": 9, "y": 40, "start": 4, "duration": 1 }]));
    s.ws = Workspace::without_cache(&s.root).unwrap();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    rested(&mut s.ws, &film, 3);
    for i in [5, 6, 7, 8, 9] {
        s.ws.live_frame(&film, i * 10 + 3, (160, 90)).unwrap();
    }
    assert!(s.ws.scenes_on_card() > 256 << 20);
    s.ws.live_frame(&film, 43, (160, 90)).unwrap();
    assert!((1..=256 << 20).contains(&s.ws.scenes_on_card()));
}

/// A title between two scenes is no reason to let go of what lies ready.
#[test]
fn a_picture_without_a_scene_leaves_the_others_ready() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film_of("between", 256);
    s.edit(json!([{ "op": "remove_layer", "id": "s4" }, { "op": "add_text", "id": "t", "text": "Words", "font": "DM Sans", "size_px": 20, "x": 9, "y": 40, "start": 4, "duration": 1 }]));
    s.ws = Workspace::without_cache(&s.root).unwrap();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    rested(&mut s.ws, &film, 3);
    let ready = s.ws.scenes_on_card();
    rested(&mut s.ws, &film, 43);
    assert_eq!(s.ws.scenes_on_card(), ready);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let unpacked = tomada::solid::shelf::count();
    s.ws.live_frame(&film, 73, (160, 90)).unwrap();
    assert_eq!(tomada::solid::shelf::count(), unpacked);
}

/// A frame lays out only the scene it shows. The others are not gone for that: they lie ready, and stay so.
#[test]
fn a_scene_that_is_not_laid_out_is_not_gone() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film_of("unlaid", 256);
    s.ws.project_create_timeline("plain.toma", 160, 90, Time::int(10), None).unwrap();
    let ops: Vec<Op> = serde_json::from_value(json!([{ "op": "add_text", "id": "t", "text": "Words", "font": "DM Sans", "size_px": 20, "x": 9, "y": 40, "start": 0, "duration": 5 }])).unwrap();
    s.ws.edit_apply("plain.toma", 0, &ops, None, None).unwrap();
    s.ws = Workspace::without_cache(&s.root).unwrap();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.live_frame(&film, 3, (160, 90)).unwrap();
    let one = s.ws.scenes_on_card();
    s.ws.live_scenes(&film, 3, || false).unwrap();
    let ready = s.ws.scenes_on_card();
    assert!(ready >= (SCENES as u64 - 1) * one, "{one} {ready}");
    // A look at another film lets go of how this one's scenes lie. Back in it, and only one of them is laid out again.
    let plain = s.ws.live_film("plain.toma", None).unwrap();
    s.ws.live_frame(&plain, 3, (160, 90)).unwrap();
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.live_frame(&film, 4, (160, 90)).unwrap();
    // Given up at once it throws nothing away either.
    s.ws.live_scenes(&film, 4, || true).unwrap();
    assert_eq!(s.ws.scenes_on_card(), ready);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let unpacked = tomada::solid::shelf::count();
    s.ws.live_scenes(&film, 4, || false).unwrap();
    assert_eq!((s.ws.scenes_on_card(), tomada::solid::shelf::count()), (ready, unpacked));
}

/// A photo of a camera is made ready like any other picture, once however often that was ended on the way, and nobody
/// waits for it who asks for something else.
#[test]
fn large_photos_are_made_ready_beside_the_preview() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film_of("photos", 256);
    std::fs::write(s.root.join("photo.glb"), model(9, 4200)).unwrap();
    let hash = s.ws.asset_import(P, "photo.glb", AssetKind::Model).unwrap().hash;
    s.edit(json!((0..=SCENES).filter(|i| ![0, 7].contains(i)).map(|i| json!({ "op": "remove_layer", "id": format!("s{i}") })).chain([json!({ "op": "set_scene", "layer": "s7", "scene": { "parts": { "thing": { "model": hash } } } })]).collect::<Vec<_>>()));
    s.ws = Workspace::without_cache(&s.root).unwrap();
    tomada::solid::shelf::clear();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.live_frame(&film, 3, (160, 90)).unwrap();
    assert!(s.ws.live_prepare(&film, || false));
    let (one, before) = (s.ws.scenes_on_card(), tomada::solid::shelf::count());
    // Ended while the first of its four is being unpacked: that one is not lost.
    let asked = std::cell::Cell::new(0);
    s.ws.live_scenes(&film, 3, || asked.replace(asked.get() + 1) > 3).unwrap();
    assert_eq!((s.ws.scenes_on_card(), tomada::solid::shelf::count() - before), (one, 0), "it did not wait for it");
    s.ws.live_scenes(&film, 3, || false).unwrap();
    assert_eq!(tomada::solid::shelf::count() - before, 4);
    assert!(s.ws.scenes_on_card() > one);
    let seen = s.ws.live_frame(&film, 73, (160, 90)).unwrap();
    assert_eq!(tomada::solid::shelf::count() - before, 4, "unpacked again");
    // It is the picture it is without, unpacked by who draws it.
    s.ws.live_rest();
    let mut other = Workspace::without_cache(&s.root).unwrap();
    assert!(other.render_frame_pixels(P, None, 73).is_ok());
    other.watch_live();
    other.live_limit(1 << 30);
    let film = other.live_film(P, None).unwrap();
    assert!(other.live_frame(&film, 73, (160, 90)).unwrap() == seen);
}

/// Who asks for another scene while a large photo is being unpacked has it, and what was made for nobody goes when the film
/// plays. That it isn't waited for is seen in src/solid/shelf.rs.
#[test]
fn a_large_photo_at_work_holds_nobody_up_and_does_not_stay() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film_of("beside", 256);
    std::fs::write(s.root.join("photo.glb"), model(9, 4200)).unwrap();
    let hash = s.ws.asset_import(P, "photo.glb", AssetKind::Model).unwrap().hash;
    // The photo is the nearest, and the scene that is asked for the furthest.
    s.edit(json!((0..=SCENES).filter(|i| ![0, 5, 9].contains(i)).map(|i| json!({ "op": "remove_layer", "id": format!("s{i}") })).chain([json!({ "op": "set_scene", "layer": "s5", "scene": { "parts": { "thing": { "model": hash } } } })]).collect::<Vec<_>>()));
    s.ws = Workspace::without_cache(&s.root).unwrap();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.live_frame(&film, 3, (160, 90)).unwrap();
    assert!(s.ws.live_prepare(&film, || false));
    tomada::solid::shelf::clear();
    let begin = |ws: &mut Workspace| {
        let asked = std::cell::Cell::new(0);
        ws.live_scenes(&film, 3, || asked.replace(asked.get() + 1) > 1).unwrap();
    };
    begin(&mut s.ws);
    s.ws.live_frame(&film, 93, (160, 90)).unwrap();
    // It is done some time, is counted, and goes when nobody will ask for it.
    let done = |ws: &Workspace, more: usize| {
        let begun = std::time::Instant::now();
        while ws.scene_pictures_held() < more {
            assert!(begun.elapsed().as_secs() < 60);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    // Its own four of 256, and one of 2100 halved once.
    let own = 4 * 256 * 256 * 4;
    done(&s.ws, own + 1050 * 1050 * 4);
    s.ws.live_playing(true);
    assert!(s.ws.scene_pictures_held() <= own);
    s.ws.live_playing(false);
}

/// A 3D scene in a scene of the film is made ready with the others, once for all the clips that show it.
#[test]
fn a_3d_scene_in_a_scene_of_the_film_is_made_ready() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film_of("inside", 64);
    std::fs::write(s.root.join("inside.glb"), model(88, 256)).unwrap();
    let hash = s.ws.asset_import(P, "inside.glb", AssetKind::Model).unwrap().hash;
    s.edit(json!([{ "op": "set_sequence", "id": "a" }]));
    s.ws.set_sequence(Some("a"));
    // By the name that one of the film itself has.
    s.edit(json!([{ "op": "set_scene", "layer": "s1", "scene": { "parts": { "thing": { "model": hash } } } }, { "op": "set_layer", "layer": "s1", "start": 0, "duration": 1 }]));
    s.ws.set_sequence(None);
    let end = SCENES as i64 + 2;
    let shown = |id: &str, start: i64| json!({ "op": "add_clip", "id": id, "media": "sequence:a", "stream": "video", "track": 0, "start": start, "duration": 1 });
    s.edit(json!([shown("one", end), shown("two", end + 1)]));
    s.ws = Workspace::without_cache(&s.root).unwrap();
    s.ws.watch_live();
    s.ws.live_limit(1 << 30);
    let film = s.ws.live_film(P, None).unwrap();
    rested(&mut s.ws, &film, 3);
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let (ready, unpacked) = (s.ws.scenes_on_card(), tomada::solid::shelf::count());
    let one = s.ws.live_frame(&film, end * 10 + 3, (160, 90)).unwrap();
    assert!(s.ws.live_frame(&film, end * 10 + 13, (160, 90)).unwrap() == one);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!((s.ws.scenes_on_card(), tomada::solid::shelf::count()), (ready, unpacked), "it was not ready");
    // It is that scene that was drawn, and not the film's of the same name.
    assert!(s.ws.live_frame(&film, 13, (160, 90)).unwrap() != one);
}

/// A large photo in a 3D scene that is in a scene of the film is made ready too, once for both clips that show it.
#[test]
fn a_large_photo_in_a_scene_of_the_film_is_made_ready() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = film_of("photo-inside", 64);
    std::fs::write(s.root.join("photo.glb"), model(9, 4200)).unwrap();
    let hash = s.ws.asset_import(P, "photo.glb", AssetKind::Model).unwrap().hash;
    s.edit(json!([{ "op": "set_sequence", "id": "a" }]));
    s.ws.set_sequence(Some("a"));
    s.edit(json!([{ "op": "set_scene", "layer": "photo", "scene": { "parts": { "thing": { "model": hash } } } }, { "op": "set_layer", "layer": "photo", "start": 0, "duration": 1 }]));
    s.ws.set_sequence(None);
    let end = SCENES as i64 + 2;
    let shown = |id: &str, start: i64| json!({ "op": "add_clip", "id": id, "media": "sequence:a", "stream": "video", "track": 0, "start": start, "duration": 1 });
    s.edit(json!([shown("one", end), shown("two", end + 1)]));
    // What it looks like where nothing was made ready.
    let fresh = |root: &PathBuf| {
        let mut ws = Workspace::without_cache(root).unwrap();
        ws.watch_live();
        ws.live_limit(1 << 30);
        ws
    };
    let mut other = fresh(&s.root);
    let film = other.live_film(P, None).unwrap();
    let want = other.live_frame(&film, end * 10 + 3, (160, 90)).unwrap();
    drop(film);
    drop(other);
    tomada::solid::shelf::clear();
    s.ws = fresh(&s.root);
    let film = s.ws.live_film(P, None).unwrap();
    rested(&mut s.ws, &film, 3);
    // The next scene is unpacked beside this, whether the card has it by now or not. That is done once its four pictures are
    // held with the four of the one that shows: from then on nothing is unpacked that is not asked for.
    let begun = std::time::Instant::now();
    while s.ws.scene_pictures_held() < 2 * 4 * 64 * 64 * 4 {
        assert!(begun.elapsed().as_secs() < 60, "{}", s.ws.scene_pictures_held());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (ready, unpacked) = (s.ws.scenes_on_card(), tomada::solid::shelf::count());
    assert!(s.ws.live_frame(&film, end * 10 + 3, (160, 90)).unwrap() == want);
    assert!(s.ws.live_frame(&film, end * 10 + 13, (160, 90)).unwrap() == want);
    // For what would be unpacked too late.
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!((s.ws.scenes_on_card(), tomada::solid::shelf::count()), (ready, unpacked), "it was not ready");
}
