use serde_json::{json, Value};
use tomada::{audio, Time, Workspace};

const P: &str = "cue.toma";
struct Root(std::path::PathBuf);
impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn edit(ws: &mut Workspace, rev: i64, ops: Value) {
    let ops: Vec<tomada::Op> = serde_json::from_value(ops).unwrap();
    ws.edit_apply(P, rev, &ops, None, None).unwrap();
}
fn measure(ws: &mut Workspace, args: Value) -> Value {
    let response = tomada::mcp::handle(
        ws,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"audio_measure","arguments":args}}),
    )
    .unwrap();
    assert_eq!(response["result"]["isError"], false, "{response}");
    response["result"]["structuredContent"].clone()
}
fn setup(name: &str) -> (Root, Workspace) {
    let root = Root(std::env::temp_dir().join(format!("tomada-timing-{}-{name}", std::process::id())));
    std::fs::create_dir_all(&root.0).unwrap();
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(16000)).unwrap();
    let mut pcm = vec![0.; 6400];
    pcm[1600..1920].fill(0.25); // 50 ms of leading silence
    std::fs::write(root.0.join("hit.wav"), audio::wav(&pcm, 16000)).unwrap();
    let media = ws.media_import(P, "hit.wav").unwrap().hash;
    let mut ops = vec![json!({"op":"set_track","track":0,"role":"effects"})];
    for (i, p) in [300, 800, 1500, 2100, 2600].into_iter().enumerate() {
        ops.push(json!({"op":"add_vector","id":format!("v{i}"),"path":"M0 0H9V9Z","start":format!("{p}/1000"),"duration":"1/15"}));
        let s = p - 50 + if i == 4 { 160 } else { 0 };
        ops.push(
            json!({"op":"add_clip","id":format!("s{i}"),"media":media,"stream":"audio","track":0,"start":format!("{s}/1000"),"source_in":0,"duration":"1/5"}),
        );
    }
    edit(&mut ws, 0, json!(ops));
    (root, ws)
}

#[test]
fn locate_and_recheck_late_hit() {
    let (_root, mut ws) = setup("late");
    let plain = measure(&mut ws, json!({"project":P,"speech":true}));
    let mut both = measure(&mut ws, json!({"project":P,"speech":true,"timing":true}));
    let t = both.as_object_mut().unwrap().remove("timing").unwrap();
    assert_eq!(plain, both);
    assert_eq!(t["status"], "review", "{t}");
    assert_eq!(t["entrances"][0]["duration_frames"], 2);
    assert_eq!(t["entrances"][2]["gap_ms"], 700);
    assert_eq!(t["checked_pairs"], 2);
    assert_eq!(
        t["changes"],
        json!([{"picture":"v4","picture_ms":2600,"effect":"s4","effect_start_sample":43360,"sound_ms":2760,"prior_pairs":4,"prior_picture_minus_sound_ms":0,"picture_shift_ms":-160}])
    );
    edit(&mut ws, 1, json!([{"op":"move_clip","id":"s4","start":"51/20"}]));
    let fixed = measure(&mut ws, json!({"project":P,"timing":true}));
    assert_eq!(fixed["timing"]["status"], "measured");
    assert_eq!(fixed["timing"]["checked_pairs"], 2);
    assert_eq!(measure(&mut ws, json!({"project":P,"revision":1,"timing":true}))["timing"], t);
}

#[test]
fn insufficient_evidence_is_explicit() {
    let (_root, mut ws) = setup("unknown");
    for extra in [json!({"start":"13/5"}), json!({"master_gain_db":-90}), json!({"tracks":[1]})] {
        let mut args = extra;
        args["project"] = json!(P);
        args["timing"] = json!(true);
        let t = measure(&mut ws, args);
        assert_eq!(t["timing"]["status"], "insufficient_pattern", "{t}");
    }
    edit(
        &mut ws,
        1,
        json!([{"op":"add_vector","id":"other","path":"M0 0H9V9Z","start":"3/2","duration":"1/10"}]),
    );
    let t = measure(&mut ws, json!({"project":P,"timing":true}));
    assert_eq!(t["timing"]["paired"], 5);
    assert_eq!(t["timing"]["checked_pairs"], 2);
    edit(&mut ws, 2, json!([{"op":"set_track","track":0,"role":"music"}]));
    let t = measure(&mut ws, json!({"project":P,"timing":true}));
    assert_eq!(t["timing"]["effect_attacks"], 0);
    assert_eq!(t["timing"]["entrances"].as_array().unwrap().len(), 6);
}

#[test]
fn report_unmatched_and_constant_offsets() {
    let (_root, mut ws) = setup("offsets");
    let ops: Vec<_> = [300, 800, 1500, 2100, 2600]
        .into_iter()
        .enumerate()
        .map(|(i, p)| json!({"op":"move_clip","id":format!("s{i}"),"start":format!("{}/1000",p-200)}))
        .collect();
    edit(&mut ws, 1, json!(ops));
    let t = measure(&mut ws, json!({"project":P,"timing":true}));
    assert_eq!(t["timing"]["picture_minus_sound_ms"], json!([150, 150, 150]));
    assert_eq!(t["timing"]["status"], "measured");
    edit(&mut ws, 2, json!([{"op":"move_clip","id":"s4","start":"279/100"}]));
    let t = measure(&mut ws, json!({"project":P,"timing":true}));
    assert_eq!(t["timing"]["status"], "partial_coverage");
    assert_eq!(t["timing"]["attacks"][4]["sound_ms"], 2840);
    assert!(t["timing"]["attacks"][4]["picture_ms"].is_null());
}

#[test]
fn silent_pacing_is_bounded_and_excludes_hidden_layers() {
    let (_root, mut ws) = setup("silent");
    let mut ops = vec![
        json!({"op":"set_track","track":0,"muted":true}),
        json!({"op":"set_layer","layer":"v0","hidden":true}),
    ];
    for i in 0..35 {
        ops.push(json!({"op":"add_vector","id":format!("title{i}"),"path":"M0 0H9V9Z","start":format!("{}/30",90+i*2),"duration":"1/15"}));
    }
    edit(&mut ws, 1, json!(ops));
    let t = measure(&mut ws, json!({"project":P,"timing":true}));
    let t = &t["timing"];
    assert_eq!(t["effect_attacks"], 0);
    assert_eq!(t["entrances"][0]["id"], "v1");
    assert_eq!(t["entrances"].as_array().unwrap().len(), 32);
    assert_eq!(t["more_entrances"], 7);
    assert_eq!(t["entrances"][5]["gap_ms"], 66);
    let slice = measure(&mut ws, json!({"project":P,"timing":true,"start":5}));
    assert_eq!(slice["timing"]["picture_moments"], 5);
}

#[test]
fn a_new_trim_breaks_the_baseline() {
    let (_root, mut ws) = setup("trim");
    edit(
        &mut ws,
        1,
        json!([
            {"op":"remove_clip","id":"s4"}
        ]),
    );
    let media = ws.media_import(P, "hit.wav").unwrap().hash;
    edit(
        &mut ws,
        2,
        json!([{"op":"add_clip","id":"other","media":media,"stream":"audio","track":0,"source_in":"1/20","start":"69/25","duration":"1/10"}]),
    );
    let t = measure(&mut ws, json!({"project":P,"timing":true}));
    assert_eq!(t["timing"]["paired"], 5);
    assert_eq!(t["timing"]["checked_pairs"], 1);
    assert_eq!(t["timing"]["changes"], json!([]));
}

#[test]
fn fast_sequence_can_alias_to_the_next_picture_and_leaves_unmatched_edges() {
    let (_root, mut ws) = setup("fast");
    // Lay the clips down in order so their 200 ms spans touch but never overlap.
    let mut ops = vec![];
    for i in 0..5 {
        ops.push(json!({"op":"set_layer","layer":format!("v{i}"),"start":format!("{}/10",3+2*i)}));
        ops.push(json!({"op":"move_clip","id":format!("s{i}"),"start":format!("{}/10",4+2*i)}));
    }
    edit(&mut ws, 1, json!(ops));
    let t = measure(&mut ws, json!({"project":P,"timing":true}));
    let t = &t["timing"];
    assert_eq!(t["status"], "partial_coverage");
    assert_eq!(t["paired"], 4);
    assert_eq!(t["attacks"][0]["picture_ms"], 500);
    assert!(t["attacks"][4]["picture_ms"].is_null());
    assert_eq!(t["changes"], json!([]));
}
