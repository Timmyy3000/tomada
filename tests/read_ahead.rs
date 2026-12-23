//! A decoder that never answers. On its own: it changes the environment of its process.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use tomada::media::{Ahead, FrameReader};

/// Letting go of clips read ahead ends their decoders, and waits for nothing they do.
#[test]
fn a_decoder_that_hangs_is_ended() {
    let program = std::env::temp_dir().join(format!("tomada-hangs-{}", std::process::id()));
    std::fs::write(&program, "#!/bin/sh\nexec sleep 600\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("TOMADA_FFMPEG", &program);
    let reader = FrameReader::open("none.mp4".as_ref(), 16, 16, 0, 9, None, None, None).unwrap();
    let ahead = Ahead::new(reader, (0..10).collect(), 2, |_, rgb| rgb.to_vec());
    std::thread::sleep(Duration::from_millis(200));
    let began = Instant::now();
    drop(ahead);
    assert!(began.elapsed() < Duration::from_secs(5), "waited {:?}", began.elapsed());
    let _ = std::fs::remove_file(&program);
}
