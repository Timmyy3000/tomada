//! What the engine does with the process that reads effect files first, with
//! scripts in its place. A test program of its own: which program is asked is
//! set once.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use tomada::effects::apart;
use tomada::{Code, Job, Workspace};

fn effect(name: &str) -> String {
    format!("/* tomada effect\n{{ \"name\": \"{name}\", \"version\": \"1\", \"description\": \"d\", \"use_when\": \"u\", \"fails_when\": \"f\", \"kind\": \"filter\", \"inputs\": [\"picture\"] }}\n*/\nfn effect(uv: vec2f) -> vec4f {{ return sample(uv); }}\n")
}

fn script(at: &Path, text: &str) {
    let made = at.with_extension("new");
    std::fs::write(&made, format!("#!/bin/sh\n{text}\n")).unwrap();
    std::fs::set_permissions(&made, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(made, at).unwrap();
}

#[test]
fn a_file_is_read_apart_once_whatever_came_of_it() {
    let root = std::env::temp_dir().join(format!("tomada-helper-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("effects")).unwrap();
    let (program, log) = (root.join("helper"), root.join("log"));
    apart::check_with(program.clone());
    let started = || std::fs::read_to_string(&log).unwrap_or_default().lines().count();
    let mut ws = Workspace::without_cache(&root).unwrap();
    let mut problems = || -> Vec<String> {
        let listed = ws.effect_list(None).unwrap().effects;
        listed.into_iter().filter(|e| e.path.is_some()).map(|e| e.problem.unwrap_or_default()).collect()
    };
    for name in ["one", "two"] {
        std::fs::write(root.join(format!("effects/{name}.wgsl")), effect(name)).unwrap();
    }

    // No helper to be had: that is no fault of the files, and is tried again.
    assert!(problems().iter().all(|p| p.contains("starting a process")));
    script(&program, &format!("echo x >> {}\nexit 1", log.display()));
    let refused = problems();
    assert!(refused.len() == 2 && refused.iter().all(|p| p.contains("nested too deep")), "{refused:?}");
    assert_eq!((problems(), started()), (refused, 2), "each file is tried once");

    // One that neither reads nor ends is given up on, also once.
    script(&program, &format!("echo x >> {}\nexec sleep 60", log.display()));
    std::fs::write(root.join("effects/three.wgsl"), effect("three")).unwrap();
    let start = Instant::now();
    assert!(problems().iter().any(|p| p.contains("10 s")));
    assert!(
        (Duration::from_secs(10)..Duration::from_secs(25)).contains(&start.elapsed()),
        "{:?}",
        start.elapsed()
    );
    problems();
    assert_eq!(started(), 3);

    // A list that is cancelled stops at the next file.
    for name in ["four", "five", "six"] {
        std::fs::write(root.join(format!("effects/{name}.wgsl")), effect(name)).unwrap();
    }
    script(&program, &format!("echo x >> {}\nsleep 1", log.display()));
    let handle = Job::new();
    ws.set_job(handle.clone());
    std::thread::spawn({
        let log = log.clone();
        move || {
            while std::fs::read_to_string(&log).unwrap().lines().count() < 4 {
                std::thread::sleep(Duration::from_millis(5));
            }
            handle.cancel();
        }
    });
    assert_eq!(ws.effect_list(None).unwrap_err().code, Code::Cancelled);
    assert_eq!(started(), 4, "one was being read, and no other was begun");
    let _ = std::fs::remove_dir_all(&root);
}
