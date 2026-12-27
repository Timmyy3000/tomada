//! `shot_make`: what it refuses, and with Blender itself what it makes and
//! what a script cannot do. The tests with Blender download 200 to 340 MB
//! into `TOMADA_MODELS` and are run by hand or by shots.yml:
//! `cargo test --test shot_make -- --ignored --test-threads 1`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;
use tomada::contract::{Agreed, Shot, ShotOrder, ShotQuality};
use tomada::{CacheConfig, Code, Job, Result, Time, Workspace};

const P: &str = "film.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-shots-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Root(dir.canonicalize().unwrap())
    }

    fn open(&self) -> Workspace {
        Workspace::with_cache(&self.0, CacheConfig { dir: Some(self.0.join("cache")), ..Default::default() }).unwrap()
    }

    fn workspace(&self, width: u32, height: u32) -> Workspace {
        let mut ws = self.open();
        ws.project_create_timeline(P, width, height, Time::int(24), None).unwrap();
        ws
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn order(name: &str, script: &str) -> ShotOrder {
    ShotOrder { name: name.into(), script: Some(script.into()), seconds: Some(Time::int(1)), ..Default::default() }
}

/// Make it, the person having agreed.
fn make(ws: &mut Workspace, order: &ShotOrder) -> Result<Shot> {
    match ws.shot_make(P, order) {
        Err(e) if e.message.contains("call shot_make again with download: ") => {
            let phrase = e.message.split("download: \"").nth(1).unwrap().split('"').next().unwrap().to_string();
            ws.shot_make(P, &ShotOrder { download: Agreed::To(phrase), ..order.clone() })
        }
        other => other,
    }
}

/// The script and the first call of the guide's example.
fn example() -> (String, serde_json::Map<String, serde_json::Value>) {
    let text = tomada::guide::read(Some("shots")).unwrap().text;
    let call: String = text.split("shot_make {\"project\"").nth(1).unwrap().split("\nshot_make").next().unwrap().lines().collect();
    let call: serde_json::Value = serde_json::from_str(&format!("{{\"project\"{call}")).unwrap();
    (call["script"].as_str().unwrap().into(), call["settings"].as_object().unwrap().clone())
}

const SCENE: &str = "bpy.ops.mesh.primitive_cube_add({});
const c = D.objects.new('camera', D.cameras.new('camera')); c.location = [0, -8, 0]; c.rotation_euler = [1.5708, 0, 0];
C.scene.collection.objects.link(c); C.scene.camera = c;";

/// What engines and Blender left in the folder for such things.
fn left_over() -> Vec<String> {
    let names = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    names.filter(|n| n.starts_with("tomada-shot-")).collect()
}

#[test]
fn what_cannot_be_is_refused_before_anything_runs() {
    let root = Root::new("refused");
    let mut ws = root.workspace(320, 180);
    let mut told = |o: ShotOrder| ws.shot_make(P, &o).unwrap_err();
    for name in ["../cup", "a/b", "a\\b", "..", "", "C:cup", "%d"] {
        assert_eq!(told(order(name, SCENE)).code, Code::InvalidRequest, "{name:?}");
    }
    assert_eq!(told(ShotOrder { seconds: None, ..order("cup", SCENE) }).code, Code::InvalidRequest);
    assert_eq!(told(ShotOrder { seconds: Some(Time::int(61)), ..order("cup", SCENE) }).code, Code::InvalidRequest);
    assert_eq!(told(ShotOrder { minutes: Some(0), ..order("cup", SCENE) }).code, Code::InvalidRequest);
    // Nothing of that name to change.
    assert_eq!(told(ShotOrder { script: None, ..order("cup", "") }).code, Code::NotFound);
    assert!(!root.0.join("shots").exists());
}

/// The film is made at the very end, so without FFmpeg nobody is asked to download Blender, and nothing is drawn.
#[test]
fn without_ffmpeg_no_download_is_asked_for() {
    if !tomada::shots_available() {
        return;
    }
    let root = Root::new("no-ffmpeg");
    root.workspace(320, 180);
    let said = |missing: Option<&str>| {
        use std::io::{BufRead, Write};
        let mut engine = std::process::Command::new(env!("CARGO_BIN_EXE_tomada-mcp"));
        engine.args(["--no-app", "--root"]).arg(&root.0).env("TOMADA_HOME", root.0.join("home")).env("TOMADA_MODELS", root.0.join("models"));
        if let Some(name) = missing {
            engine.env(name, root.0.join("not-there"));
        }
        let mut engine = engine.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let mut to = engine.stdin.take().unwrap();
        for m in [
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "shot_make", "arguments": { "project": P, "name": "cup", "script": SCENE, "seconds": 1 } } }),
        ] {
            writeln!(to, "{m}").unwrap();
        }
        let mut answers = std::io::BufReader::new(engine.stdout.take().unwrap()).lines().map(|l| l.unwrap());
        let answer = answers.find(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["id"] == 2).expect("an answer");
        drop(to);
        engine.wait().unwrap();
        answer
    };
    for name in ["TOMADA_FFMPEG", "TOMADA_FFPROBE"] {
        let text = said(Some(name));
        assert!(text.contains("cannot run") && text.contains("not-there") && !text.contains("again with download"), "{name}: {text}");
    }
    let text = said(None);
    assert!(text.contains("again with download"), "{text}");
}

/// A script that came with a project is shown, not run.
#[test]
fn a_script_from_elsewhere_does_not_run_by_its_name() {
    let root = Root::new("stranger");
    let mut ws = root.workspace(320, 180);
    std::fs::create_dir(root.0.join("shots")).unwrap();
    let script = format!("{SCENE} // from elsewhere {}", std::process::id());
    let media = json!({ "hash": "0", "name": "cup.mov", "path": "shots/cup.mov", "bytes": 1 });
    let shot = json!({ "name": "cup", "media": media, "sheet": "shots/cup.png", "quality": "preview", "settings": {}, "seconds": "1", "frames": 24, "took_s": 1.0, "reused": false });
    let note = json!({ "name": "cup", "tool": "baku 0.7.5", "script": script, "settings": {}, "seconds": "1", "made": 1, "shot": shot });
    std::fs::write(root.0.join("shots/cup-0123456789ab.json"), note.to_string()).unwrap();
    let e = ws.shot_make(P, &ShotOrder { name: "cup".into(), ..Default::default() }).unwrap_err();
    assert!(e.code == Code::InvalidRequest && e.message.contains("came with this project") && e.message.contains(&script), "{e}");
}

#[cfg(unix)]
#[test]
fn a_linked_folder_is_not_written_to() {
    let root = Root::new("linked");
    let mut ws = root.workspace(320, 180);
    let away = Root::new("away");
    std::os::unix::fs::symlink(&away.0, root.0.join("shots")).unwrap();
    assert_eq!(ws.shot_make(P, &order("cup", SCENE)).unwrap_err().code, Code::UnsafePath);
}

#[test]
#[ignore = "downloads Blender"]
fn the_guides_cup_is_made_and_made_blue() {
    if !tomada::shots_available() {
        return;
    }
    let root = Root::new("cup");
    let mut ws = root.workspace(640, 360);
    let (script, settings) = example();
    let first = ShotOrder { name: "cup".into(), script: Some(script), settings: Some(settings), seconds: Some(Time::int(1)), ..Default::default() };
    // Asked first, unless an earlier test did.
    let red = match ws.shot_make(P, &first) {
        Err(e) if e.code == Code::NotFound => {
            println!("{e}");
            for word in ["MB", "github.com/anomalyco/baku", "GPL", "on the processor"] {
                assert!(e.message.contains(word), "{word}: {e}");
            }
            make(&mut ws, &first).unwrap()
        }
        made => made.unwrap(),
    };
    let video = red.media.video.clone().unwrap();
    assert_eq!((red.frames, video.frames, video.width, video.height, red.reused), (24, 24, 160, 90, false));
    assert!(serde_json::to_value(&video).unwrap()["clear"] == json!(true), "{video:?}");
    assert!(root.0.join(&red.sheet).metadata().unwrap().len() > 2_000);
    println!("preview took {} s", red.took_s);

    // Only the colour is said.
    let blue = ShotOrder { name: "cup".into(), settings: json!({ "colour": [0.02, 0.12, 0.67] }).as_object().cloned(), ..Default::default() };
    let made = make(&mut ws, &blue).unwrap();
    assert!(made.media.hash != red.media.hash && made.frames == 24 && !made.reused);
    // The red one is still there, and is not made twice.
    let again = make(&mut ws, &first).unwrap();
    assert!(again.reused && again.media.hash == red.media.hash);
    let half = make(&mut ws, &ShotOrder { quality: Some(ShotQuality::Half), ..blue }).unwrap();
    assert_eq!(half.media.video.unwrap().width, 320);
    println!("half took {} s", half.took_s);

    // What shows is a cup before nothing: the middle is drawn and a corner is not.
    let at = |x: u32, y: u32| {
        let out = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(root.0.join(&made.media.path))
            .args(["-vf", &format!("crop=1:1:{x}:{y}"), "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .output()
            .unwrap();
        out.stdout
    };
    let (middle, corner) = (at(80, 45), at(1, 1));
    assert!(middle[3] > 250 && middle[2] > middle[0] && corner[3] == 0, "{middle:?} {corner:?}");
    assert_eq!(left_over(), Vec::<String>::new());
}

#[test]
#[ignore = "downloads Blender"]
fn a_script_gets_out_nowhere() {
    if !tomada::shots_available() {
        return;
    }
    let root = Root::new("nosy");
    let mut ws = root.workspace(320, 180);
    let outside = Root::new("outside");
    std::fs::write(outside.0.join("secret.txt"), "found").unwrap();
    // A picture, two by two pixels, that would show.
    let png = std::process::Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "color=red:s=2x2", "-frames:v", "1"]).arg(outside.0.join("secret.png")).status().unwrap();
    assert!(png.success());
    let at = |name: &str| outside.0.join(name).to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let script = format!(
        "{SCENE}
const through = [], P = params;
const attempt = async (name, work) => {{ try {{ await work(); through.push(name); }} catch (e) {{}} }};
C.scene.render.engine = 'CYCLES'; C.scene.cycles.samples = 1;
await attempt('read', () => fs.read(P.secret));
await attempt('write', () => fs.write(P.out + '-fs', 'x'));
await attempt('save', () => ba.session.save({{path: P.out + '-save.blend', copy: true}}));
await attempt('operator', () => bpy.ops.wm.save_as_mainfile({{filepath: P.out + '-operator.blend', copy: true}}));
await attempt('draw', () => ba.render.frame({{path: P.out + '-frame.png', width: 16, height: 16, samples: 1}}));
await attempt('picture', () => {{ if (!(D.images.load(P.picture).pixels[0] > 0)) throw new Error('empty'); }});
await attempt('python', () => {{ const t = D.texts.new('t'); t.write('x = 1'); return bpy.ops.text.run_script(); }});
await attempt('fetch', () => fetch('http://127.0.0.1/'));
C.scene.render.use_compositing = true;
const t = D.node_groups.new('Comp', 'CompositorNodeTree'); C.scene.compositing_node_group = t;
t.interface.new_socket('Image', {{in_out: 'OUTPUT', socket_type: 'NodeSocketColor'}});
const l = t.nodes.new('CompositorNodeRLayers'), o = t.nodes.new('CompositorNodeOutputFile');
o.directory = P.folder; o.file_name = 'written-node'; o.file_output_items.new('RGBA', 'Image');
t.links.new(l.outputs[0], o.inputs[0]); t.links.new(l.outputs[0], t.nodes.new('NodeGroupOutput').inputs[0]);
await attempt('node', () => ba.render.frame({{path: P.inside, width: 16, height: 16, samples: 1}}).then(() => {{ throw new Error('looked at from outside'); }}));
if (through.length) throw new Error('GOT OUT: ' + through.join(' '));"
    );
    let settings = json!({ "secret": at("secret.txt"), "picture": at("secret.png"), "out": at("written"), "folder": at(""), "inside": "frame.png" });
    let made = make(&mut ws, &ShotOrder { settings: settings.as_object().cloned(), ..order("nosy", &script) });
    let mut there: Vec<_> = std::fs::read_dir(&outside.0).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    there.sort();
    assert_eq!(there, ["secret.png", "secret.txt"]);
    made.unwrap();
}

#[test]
#[ignore = "downloads Blender"]
fn it_keeps_to_its_time_and_stops_when_told() {
    if !tomada::shots_available() {
        return;
    }
    let root = Root::new("time");
    let mut ws = root.workspace(1920, 1080);
    // Said after one frame, not after a long wait for nothing. Half quality, and two minutes, so one frame fits on a slow
    // machine, while the whole 60 s shot does not: then the estimate is given after that first frame.
    let long = ShotOrder { seconds: Some(Time::int(60)), quality: Some(ShotQuality::Half), minutes: Some(2), ..order("long", SCENE) };
    let e = make(&mut ws, &long).unwrap_err();
    assert!(e.message.contains("1440 frames would take about") && e.message.contains("minutes:"), "{e}");
    println!("{e}");
    // A script that never ends.
    let job = Job::new();
    ws.set_job(job.clone());
    let stop = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(6));
        job.cancel();
    });
    let began = Instant::now();
    assert_eq!(make(&mut ws, &order("endless", "while (true) {}")).unwrap_err().code, Code::Cancelled);
    assert!(began.elapsed() < Duration::from_secs(12), "{:?}", began.elapsed());
    stop.join().unwrap();
    ws.set_job(Job::new());
    let began = Instant::now();
    let e = make(&mut ws, &ShotOrder { minutes: Some(1), ..order("endless", "while (true) {}") }).unwrap_err();
    assert!(e.code == Code::Render && (55..80).contains(&began.elapsed().as_secs()), "{e} after {:?}", began.elapsed());
    // A fault is told in its own words, and nothing of any of this stays.
    let e = make(&mut ws, &order("fault", "D.objects.nothing.like_this()")).unwrap_err();
    assert!(e.message.starts_with("the script failed: "), "{e}");
    println!("{e}");
    let e = make(&mut ws, &order("dark", "bpy.ops.mesh.primitive_cube_add({})")).unwrap_err();
    assert!(e.message.contains("there is no camera"), "{e}");
    let shots: Vec<_> = std::fs::read_dir(root.0.join("shots")).into_iter().flatten().flatten().map(|e| e.file_name()).collect();
    assert!(shots.is_empty() && left_over().is_empty(), "{shots:?} {:?}", left_over());
}

/// Shared memory isn't counted against RLIMIT_DATA on Linux, so the real size is watched instead.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "downloads Blender"]
fn shared_memory_beyond_the_cap_is_caught() {
    if !tomada::shots_available() {
        return;
    }
    let root = Root::new("shm");
    let mut ws = root.workspace(320, 180);
    std::env::set_var("TOMADA_SHOT_MEMORY", "900000000");
    // Hold about a gigabyte, touched so it is resident: over the 900 MB cap the watch sees, but under Baku's own
    // multi-gigabyte heap cap, so only the real-size watch can catch it. Chunks stay within one array's length limit.
    let script = format!("{SCENE}\nconst keep = []; for (let i = 0; i < 256; i++) {{ const a = new Uint8Array(4000000); for (let j = 0; j < a.length; j += 4096) a[j] = 1; keep.push(a); }}");
    let e = make(&mut ws, &order("shm", &script)).unwrap_err();
    std::env::remove_var("TOMADA_SHOT_MEMORY");
    println!("{e}");
    assert_eq!(e.code, Code::OutOfMemory, "{e}");
    make(&mut ws, &order("small", SCENE)).unwrap();
}

/// More than it may hold: it ends, the engine doesn't, and says why.
#[test]
#[ignore = "downloads Blender"]
fn it_keeps_to_its_memory() {
    if !tomada::shots_available() {
        return;
    }
    let root = Root::new("memory");
    let mut ws = root.workspace(320, 180);
    std::env::set_var("TOMADA_SHOT_MEMORY", "900000000");
    let script = format!("{SCENE}\nconst keep = []; for (let i = 0; i < 60; i++) keep.push(new Float64Array(8000000).fill(i));");
    let e = make(&mut ws, &order("large", &script)).unwrap_err();
    std::env::remove_var("TOMADA_SHOT_MEMORY");
    println!("{e}");
    assert_eq!(e.code, Code::OutOfMemory, "{e}");
    make(&mut ws, &order("small", SCENE)).unwrap();
    assert!(Path::new(&root.0).join("shots").is_dir());
}
