//! An effect that passes its check can also be written out for the systems the
//! tests do not run on. naga's writers go down into expressions and blocks on
//! the stack, and on Windows and a Mac that happens in the engine itself.

use naga::back::{hlsl, msl};
use tomada::effects::{builtin, File, MAX_NESTED};
use tomada::Code;

fn effect(body: &str) -> String {
    format!("/* tomada effect\n{{ \"name\": \"x\", \"version\": \"1\", \"description\": \"d\", \"use_when\": \"u\", \"fails_when\": \"f\", \"kind\": \"filter\", \"inputs\": [\"picture\"] }}\n*/\nfn effect(uv: vec2f) -> vec4f {{\nvar x = uv.x;\n{body}\nreturn vec4f(x); }}\n")
}

/// Shapes that lie `n` deep in themselves.
fn shapes(n: usize) -> Vec<(&'static str, String)> {
    // naga itself takes no more than 127 braces.
    let nested = |open: &str, close: &str| format!("{}{}", open.repeat(n / 2), close.repeat(n / 2));
    vec![
        ("a sum", format!("x = x{};", " + x".repeat(n))),
        ("brackets", format!("x = {}x{};", "x + (".repeat(n), ")".repeat(n))),
        ("calls", format!("x = {}x{};", "abs(".repeat(n), ")".repeat(n))),
        ("else if", format!("if (x < 0.0) {{ x = 0.0; }}{}", " else if (x > 2.0) { x = 1.0; }".repeat(n))),
        ("blocks", nested("if (x > 0.1) { x += 0.1; ", "}")),
    ]
}

fn write(file: &File) {
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&file.module)
        .unwrap();
    let options = hlsl::Options {
        fake_missing_bindings: true,
        ..Default::default()
    };
    hlsl::Writer::new(&mut String::new(), &options).write(&file.module, &info, None).unwrap();
    let options = msl::Options {
        fake_missing_bindings: true,
        lang_version: (2, 0),
        ..Default::default()
    };
    msl::write_string(&file.module, &info, &options, &Default::default()).unwrap();
}

#[test]
fn what_passes_can_be_written_out_on_the_drawing_thread() {
    // As small as the thread effect files are drawn on, and then a quarter of it.
    for stack in [2 << 20, 512 << 10] {
        let work = || {
            for (what, code) in shapes(100) {
                write(&File::parse(&effect(&code)).unwrap_or_else(|e| panic!("{what}: {e}")));
            }
            write(&File::parse(tomada::effects::TEMPLATE.replace("\"template\"", "\"mine\"").as_str()).unwrap());
            // The deepest there is.
            let sum = |n: usize| File::parse(&effect(&format!("x = x{};", " + 1.0 * x".repeat(n))));
            let most = (100..MAX_NESTED + 2).rev().find_map(|n| sum(n).ok().map(|f| (n, f))).unwrap();
            assert!(most.0 > MAX_NESTED - 5, "{}", most.0);
            write(&most.1);
        };
        std::thread::Builder::new().stack_size(stack).spawn(work).unwrap().join().unwrap();
    }
}

/// So a change to one that only Windows or a Mac would refuse is seen here too.
#[test]
fn every_effect_of_our_own_can_be_written_out() {
    assert!(!builtin::all().is_empty());
    for file in builtin::all() {
        println!("{}", file.manifest.name);
        write(file);
    }
}

#[test]
fn what_lies_too_deep_is_refused_by_its_line() {
    let work = || {
        for (what, code) in shapes(MAX_NESTED + 10) {
            let e = File::parse(&effect(&code)).expect_err(what);
            assert!(e.code == Code::InvalidEffect && e.message.starts_with("line 6: "), "{what}: {e}");
            println!("{what}: {}", &e.message[..e.message.len().min(160)]);
        }
        // Many steps with names of their own lie side by side.
        let steps: String = (0..1000)
            .map(|i| format!("let a{} = {} + 1.0;\n", i + 1, if i == 0 { "x".into() } else { format!("a{i}") }))
            .collect();
        write(&File::parse(&effect(&format!("{steps}x = a1000;"))).unwrap());
    };
    std::thread::Builder::new().stack_size(16 << 20).spawn(work).unwrap().join().unwrap();
}
