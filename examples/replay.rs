//! Reopen a project through the SDK, verify its history and render the head.
//! `cargo run --example replay -- <workspace root> <project.toma> <output.png>`

fn main() -> Result<(), tomada::Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, project, output] = args.as_slice() else {
        eprintln!("usage: replay <workspace root> <project.toma> <output.png>");
        std::process::exit(2);
    };
    let mut ws = tomada::Workspace::without_cache(root)?;
    let replay = ws.project_replay(project)?;
    let render = ws.render_png(project, output, None, true)?;
    println!("{}", serde_json::json!({ "replay": replay, "render": render }));
    Ok(())
}
