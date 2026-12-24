//! A project in a folder below the root says at once that the app may not
//! find media outside that folder, when there is any.

use serde_json::json;
use tomada::{Request, Workspace};

#[test]
fn a_project_is_told_of_media_outside_its_folder() {
    let dir = std::env::temp_dir().join(format!("tomada-place-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for folder in ["work/cuts/clips", "work/footage", "work/.kept", "other"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    let put = |file: &str| std::fs::write(dir.join(file), "").unwrap();
    let mut ws = Workspace::without_cache(&dir.join("work")).unwrap();
    ws.add_root(&dir.join("other")).unwrap();
    let mut create = |project: &str| {
        let request: Request = serde_json::from_value(json!({ "tool": "project_create", "args": { "project": project, "width": 64, "height": 64, "frame_rate": 30 } })).unwrap();
        ws.execute(request).unwrap()
    };
    // Its own media are found from its folder, and nothing else here is media the root can reach.
    for file in ["work/cuts/a.mp4", "work/cuts/clips/b.mp4", "work/notes.txt", "work/.kept/c.mp4", "above.mp4"] {
        put(file);
    }
    assert!(create("cuts/first.toma").get("notes").is_none());
    // In a folder beside it, and further up.
    for (file, name) in [("work/footage/Founder.MP4", "footage/Founder.MP4"), ("work/screen.mov", "screen.mov")] {
        put(file);
        let below = create(&format!("cuts/{}.toma", name.len()));
        let note = below["notes"][0].as_str().unwrap();
        assert!(note.contains("in \"cuts\", a folder below the workspace root") && note.contains(&format!("such as {name:?}")) && note.contains(&format!("as \"{}.toma\"", name.len())), "{note}");
    }
    // By its whole path as well, and from deeper.
    let whole = dir.join("work/cuts/clips/whole.toma");
    assert!(create(whole.to_str().unwrap())["notes"][0].as_str().unwrap().contains("such as \"cuts/a.mp4\""));
    // In the root itself, and in another root, there is nothing to say.
    let other = dir.join("other/there.toma");
    for fine in ["film.toma", other.to_str().unwrap()] {
        assert!(create(fine).get("notes").is_none(), "{fine}");
    }
    // It is said when the project is made, and not again.
    let status: Request = serde_json::from_value(json!({ "tool": "project_status", "args": { "project": "cuts/10.toma", "detail": "full" } })).unwrap();
    assert!(ws.execute(status).unwrap().get("notes").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}
