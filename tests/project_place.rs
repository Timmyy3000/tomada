//! A project in a folder below the root says at once that the app may not find its media.

use serde_json::json;
use tomada::{Request, Workspace};

#[test]
fn a_project_below_the_root_is_told_of_and_one_in_it_is_not() {
    let dir = std::env::temp_dir().join(format!("tomada-place-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("work/cuts")).unwrap();
    std::fs::create_dir_all(dir.join("other")).unwrap();
    let mut ws = Workspace::without_cache(&dir.join("work")).unwrap();
    ws.add_root(&dir.join("other")).unwrap();
    let mut create = |project: &str| {
        let request: Request = serde_json::from_value(json!({ "tool": "project_create", "args": { "project": project, "width": 64, "height": 64, "frame_rate": 30 } })).unwrap();
        ws.execute(request).unwrap()
    };
    let below = create("cuts/scratch.toma");
    let note = below["notes"][0].as_str().unwrap();
    assert!(note.contains("in \"cuts\", a folder below the workspace root") && note.contains("as \"scratch.toma\""), "{note}");
    // By its whole path as well.
    let whole = dir.join("work/cuts/whole.toma");
    assert!(create(whole.to_str().unwrap())["notes"].is_array());
    // In the root itself, and in another root, whose media have whole paths, there is nothing to say.
    let other = dir.join("other/there.toma");
    for fine in ["film.toma", other.to_str().unwrap()] {
        assert!(create(fine).get("notes").is_none(), "{fine}");
    }
    // It is said when the project is made, and not again.
    let status: Request = serde_json::from_value(json!({ "tool": "project_status", "args": { "project": "cuts/scratch.toma", "detail": "full" } })).unwrap();
    assert!(ws.execute(status).unwrap().get("notes").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}
