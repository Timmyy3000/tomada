use super::file::{Input, Param};
use super::*;
use crate::contract::Code;

const HEAD: &str = r#"/* tomada effect
{
  "name": "mine", "version": "1", "description": "d", "use_when": "u", "fails_when": "f",
  "kind": "filter", "inputs": ["picture"],
  "params": [{ "name": "amount", "type": "number", "label": "Amount", "unit": "fraction", "min": 0, "max": 1, "default": 0.5 }]
}
*/
"#;

fn with(code: &str) -> crate::contract::Result<File> {
    File::parse(&format!("{HEAD}{code}"))
}

fn body(code: &str) -> crate::contract::Result<File> {
    with(&format!("fn effect(uv: vec2f) -> vec4f {{\n{code}\nreturn sample(uv);\n}}\n"))
}

#[test]
fn the_template_is_a_file_that_passes() {
    let file = File::parse_own(TEMPLATE).unwrap();
    assert_eq!(file.manifest.params.len(), 5, "one of each kind");
    assert!(file.manifest.takes(Input::Time) && !file.manifest.takes(Input::Seed));
    assert!(file.work > 500 && file.work < MAX_WORK / 10, "{}", file.work);
    // Its name is kept, so a copy has to be given its own.
    let copied = File::parse(TEMPLATE).unwrap_err();
    assert!(copied.code == Code::InvalidEffect && copied.message.contains("derived_from"), "{copied}");
    File::parse(&TEMPLATE.replace("\"name\": \"template\"", "\"name\": \"dusk\"")).unwrap();
}

#[test]
fn line_endings_do_not_change_the_hash() {
    let unix = body("").unwrap();
    let windows = File::parse(&format!("\u{feff}{}", unix.source.replace('\n', "\r\n"))).unwrap();
    assert_eq!((unix.hash.as_str(), unix.source.as_str()), (windows.hash.as_str(), windows.source.as_str()));
    assert_eq!(unix.hash, crate::state::sha256_hex(unix.source.as_bytes()));
}

/// A project holds a built-in effect by its hash. When a file here changes,
/// put the hash it had in `EARLIER`, or old projects would ask to be allowed.
#[test]
fn built_in_files_keep_their_hashes() {
    let held: Vec<(&str, &str)> = builtin::all().iter().map(|f| (f.manifest.name.as_str(), &f.hash[..16])).collect();
    assert_eq!(
        held,
        [
            ("colour_adjust", "64a5b5150475eb02"),
            ("glow", "64df6ac2b02a3a33"),
            ("soft_shadow", "3c285cffc5bbf174"),
            ("block_wipe", "76fe5281cc0f52cc"),
            ("green_screen", "b4c3b1aa3f96940c"),
            ("sparks", "b2774c9034689976"),
            ("grade", "1bf1e40420983785")
        ]
    );
}

/// Every error names the author's own line, whatever Tomada adds below.
#[test]
fn an_error_names_the_line_in_the_file() {
    let code = 8; // the first line after HEAD, counted from 1
    let at = |file: crate::contract::Result<File>, line: usize, says: &str| {
        let e = file.expect_err(says);
        assert_eq!(e.code, Code::InvalidEffect, "{e}");
        assert!(e.message.starts_with(&format!("line {line}: ")), "line {line}, {says}: {e}");
        assert!(e.message.contains(says), "{says}: {e}");
    };
    at(
        with("fn effect(uv: vec2f) -> vec4f {\n  let a = 1.0;\n  return tint(uv);\n}\n"),
        code + 2,
        "tint",
    );
    at(
        with("fn effect(uv: vec2f) -> vec4f {\n  return sample(uv) + vec3f(1.0);\n}\n"),
        code + 1,
        "(of type vec4f) and",
    );
    at(
        with("fn effect(uv: vec2f) -> vec4f {\n  let t = time;\n  return sample(uv);\n}\n"),
        code + 1,
        "put \"time\" in the manifest's inputs",
    );
    at(
        with("fn effect(uv: vec2f) -> vec4f {\n  let s = seed;\n  return sample(uv);\n}\n"),
        code + 1,
        "put \"seed\"",
    );
    // A brace left open is the author's, not Tomada's.
    at(with("fn effect(uv: vec2f) -> vec4f {\n  return sample(uv);\n"), code + 1, "missing }");
    at(
        with("fn luma(c: vec3f) -> f32 { return c.r; }\nfn effect(uv: vec2f) -> vec4f { return sample(uv); }\n"),
        code,
        "Tomada has a helper",
    );
    at(with("fn effect(uv: vec2f) -> vec3f {\n  return sample(uv).rgb;\n}\n"), code, "returns vec4f");
    // The manifest's lines count too.
    at(File::parse(&HEAD.replace("\"max\": 1,", "\"max\": 1 oops,")), 5, "the manifest");
    at(File::parse(&HEAD.replace("\"kind\": \"filter\"", "\"kind\": \"swirl\"")), 4, "swirl");
    at(
        File::parse("fn effect(uv: vec2f) -> vec4f { return vec4f(1.0); }"),
        1,
        "starts with its manifest",
    );
    let missing = with("fn other(uv: vec2f) -> vec4f { return sample(uv); }\n").unwrap_err();
    assert!(missing.message.contains("no function \"effect\""), "{missing}");
}

#[test]
fn a_loop_needs_an_end_that_can_be_counted() {
    for (code, why) in [
        ("var s = 0.0; for (var i = 0; i < 64; i++) { s += f32(i); }", "up"),
        ("for (var i = 64; i > 0; i--) { }", "down"),
        (
            "for (var i = 0u; i <= 10u; i += 2u) { if (f32(i) > params.amount) { break; } }",
            "unsigned, with a way out",
        ),
        ("const N = 16; for (var i = 0; i < N * 2; i = i + 1) { }", "a constant of the author's"),
        ("for (var a = 0.0; a < 6.28; a += 0.1) { }", "a fraction"),
        ("for (var x = -4; x <= 4; x++) { for (var y = -4; y <= 4; y++) { } }", "one inside another"),
        ("for (var i = 0; 8 > i; i++) { continue; }", "turned round, going on"),
        ("for (var i = 0; i < 64 && params.amount > 0.1; i++) { }", "with a second condition"),
    ] {
        body(code).unwrap_or_else(|e| panic!("{why}: {e}"));
    }
    for (code, why) in [
        ("loop { }", "none"),
        ("while (params.amount >= 0.0) { }", "a param"),
        ("var i = 0; while (i < 10) { }", "never counted"),
        ("var i = 0; loop { i++; if (i > 10) { break; } }", "counted in its body"),
        ("for (var i = 0; i < i32(params.amount * 10.0); i++) { }", "an end from a param"),
        ("for (var i = i32(params.amount); i < 10; i++) { }", "a start from a param"),
        ("for (var i = 0; i < 10; i++) { i = 0; }", "set back"),
        ("for (var i = 0; i < 10; i++) { let p = &i; *p = 0; }", "set back through a pointer"),
        ("for (var i = 0; i < 10; i++) { back(&i); }", "set back by a function"),
        ("for (var i = 0; i < 10; i--) { }", "the wrong way"),
        ("for (var i = 0; i < 10; i += 0) { }", "no step"),
        ("for (var i = 0; i != 11; i += 2) { }", "past its end"),
        ("for (var i = 10u; i >= 0u; i--) { }", "never below 0"),
        ("for (var i = 2147483000; i <= 2147483647; i++) { }", "wrapping round"),
        ("for (var a = 100000000.0; a < 100000010.0; a += 0.1) { }", "a step lost to rounding"),
        ("for (var i = 0; i < 100000; i++) { }", "too many turns"),
        ("for (;;) { }", "nothing"),
        ("for (var a = 0.0; a < 1.0e-37; a += 1.0e-39) { }", "a step some cards take for zero"),
        ("var i = 0; let go = i < 10; for (; go; i++) { }", "a condition worked out once, before it"),
        ("var i = 0; let n = i + 1; for (; i < 10; i = n) { }", "a step worked out once, before it"),
        ("var i = 0; let was = i; for (; was < 10; i++) { }", "a count read once, before it"),
        ("var i = 0; let was = i; for (; i < 10; i = was + 1) { }", "a step from a count read once"),
        (
            "var i = 0; let was = i; for (; was < 10 && params.amount > 0.0; i++) { }",
            "one half of a condition, read once",
        ),
    ] {
        let file = with(&format!(
            "fn back(p: ptr<function, i32>) {{ *p = 0; }}\nfn effect(uv: vec2f) -> vec4f {{\n{code}\nreturn sample(uv);\n}}\n"
        ));
        let e = file.err().unwrap_or_else(|| panic!("{why}: taken"));
        assert!(e.message.starts_with("line 10: this loop has no fixed end"), "{why}: {e}");
    }
}

#[test]
fn the_work_of_one_pixel_is_counted_and_capped() {
    let plain = body("").unwrap().work;
    let some = body("var c = vec4f(0.0); for (var i = 0; i < 100; i++) { c += sample(uv); }").unwrap().work;
    assert!(some > plain + 100 * 20, "a hundred samples: {some}, none: {plain}");
    let e = body("var c = vec4f(0.0); for (var i = 0; i < 200; i++) { for (var j = 0; j < 200; j++) { c += sample(uv); } }").unwrap_err();
    assert!(e.message.contains("operations for one pixel"), "{e}");
    // Also through functions that call functions.
    let e = with("fn a(uv: vec2f) -> vec4f { var c = vec4f(0.0); for (var i = 0; i < 90; i++) { c += sample(uv); } return c; }\nfn b(uv: vec2f) -> vec4f { var c = vec4f(0.0); for (var i = 0; i < 90; i++) { c += a(uv); } return c; }\nfn effect(uv: vec2f) -> vec4f { return b(uv); }\n").unwrap_err();
    assert!(e.message.contains("operations for one pixel"), "{e}");
}

/// What is moved counts by its size, in every way of moving it.
#[test]
fn large_values_are_weighed() {
    let arrays = "struct Many { all: array<vec4f, 1024> }\nfn fresh() -> Many { var m: Many; return m; }\nfn first(m: Many) -> f32 { return m.all[0].x; }\nfn idle() { var m: array<vec4f, 1024>; m[0] = vec4f(1.0); }\n";
    for (code, why) in [
        (
            "var a: array<vec4f, 1024>; var b: array<vec4f, 1024>; for (var i = 0; i < 1000; i++) { b = a; a = b; }",
            "copied to and fro",
        ),
        ("var m: Many; for (var i = 0; i < 200; i++) { m = fresh(); }", "returned"),
        ("var m: Many; var x = 0.0; for (var i = 0; i < 200; i++) { x += first(m); }", "handed over"),
        ("for (var i = 0; i < 200; i++) { idle(); }", "set to zero at each call"),
        ("var m: Many; for (var i = 0; i < 200; i++) { m = Many(); }", "set to zero in place"),
    ] {
        let e = with(&format!("{arrays}fn effect(uv: vec2f) -> vec4f {{\n{code}\nreturn sample(uv);\n}}\n")).expect_err(why);
        assert!(e.message.contains("operations for one pixel"), "{why}: {e}");
    }
    // One pixel of a large array costs what one pixel does.
    let small = body("var a: array<vec4f, 1024>; for (var i = 0; i < 1000; i++) { a[i] = vec4f(1.0); }")
        .unwrap()
        .work;
    assert!(small < 20_000, "{small}");
}

/// Room made by hand between the members of a struct wraps round too, and one
/// backend writes it out line by line.
#[test]
fn a_struct_has_its_natural_layout() {
    for (members, why) in [
        ("@size(4294967280u) a: vec4f, b: vec4f, c: vec4f", "a size that wraps"),
        ("@ /* so */ size(4096) a: vec4f, b: vec4f", "a size, with a comment in it"),
        ("a: vec4f, @align(4096) b: vec4f", "an alignment"),
        ("a: vec4f, @size(2048) b: vec4f", "a size at the end"),
    ] {
        let file = with(&format!(
            "struct Big {{ {members} }}\nfn effect(uv: vec2f) -> vec4f {{ var b: Big; b.a = sample(uv); return b.a; }}\n"
        ));
        let e = file.err().unwrap_or_else(|| panic!("{why}: taken"));
        assert!(e.message.starts_with("line 8: ") && e.message.contains("@size or @align"), "{why}: {e}");
    }
    with("struct Many { a: f32, b: vec3f, c: bool, d: mat3x3f, e: array<vec2f, 3>, f: vec2f }\nstruct More { a: f32, m: Many, z: array<Many, 2> }\nfn effect(uv: vec2f) -> vec4f { var b: More; b.m.f = uv; return vec4f(b.m.f, 0.0, 1.0); }\n").unwrap();
}

/// The condition is worked out once more than the loop turns.
#[test]
fn a_loop_that_never_turns_still_asks() {
    let long = " && uv.x < 2.0".repeat(200);
    let of = |condition: &str| body(&format!("for (var i = 0; i < 1000; i++) {{ for (var j = 0; j < 0{condition}; j++) {{ }} }}"));
    assert!(of("").unwrap().work < 50_000);
    let e = of(&long).expect_err("a thousand times two hundred comparisons");
    assert!(e.message.contains("operations for one pixel"), "{e}");
}

/// naga writes code no card can take for two dynamic indexes into one value
/// that is in no variable.
#[test]
fn a_value_is_indexed_once_unless_it_is_in_a_variable() {
    let effect = "fn effect(uv: vec2f) -> vec4f {\nlet i = i32(uv.x * 3.0); let j = i32(uv.y * 3.0);\n";
    for (code, why) in [
        ("var a: array<f32, 4>; let w = a;\nreturn vec4f(w[i] * w[j]);\n}", "held by let"),
        ("var a: mat4x4f; let w = a;\nreturn w[i] * w[j];\n}", "a matrix"),
        (
            "var a: array<f32, 4>;\nreturn vec4f(both(a, i, j));\n}\nfn both(w: array<f32, 4>, i: i32, j: i32) -> f32 { return w[i] * w[j]; }",
            "an argument",
        ),
    ] {
        let e = with(&format!("{effect}{code}\n")).err().unwrap_or_else(|| panic!("{why}: taken"));
        assert!(e.message.contains("put it in a var first") && e.message.starts_with("line "), "{why}: {e}");
    }
    for code in [
        "var a: array<f32, 4>; let w = a;\nreturn vec4f(w[i] * w[2]);\n}",
        "var a: array<f32, 4>;\nreturn vec4f(a[i] * a[j]);\n}",
        "let v = vec4f(uv, uv);\nreturn vec4f(v[i] * v[j]);\n}",
    ] {
        with(&format!("{effect}{code}\n")).unwrap_or_else(|e| panic!("{code}: {e}"));
    }
}

/// Tables are what effects are made of: where one is refused, what is said to
/// do is enough.
#[test]
fn a_table_that_is_refused_is_taken_from_a_variable() {
    let table = |n: usize, ty: &str| format!("const TABLE = array<{ty}, {n}>({});\n", vec![format!("{ty}(0.5)"); n].join(", "));
    let reads = |name: &str| (0..8).map(|k| format!("s += {name}[(j + {k}) % 512];\n")).collect::<String>();
    let colours = |held: &str, name: &str| {
        format!(
            "{}fn effect(uv: vec2f) -> vec4f {{\nlet j = i32(uv.x * 500.0); var s = vec3f(0.0); {held}\n{}return vec4f(s, 1.0);\n}}\n",
            table(512, "vec3f"),
            reads(name)
        )
    };
    let points = |held: &str, name: &str| {
        format!(
            "{}fn effect(uv: vec2f) -> vec4f {{\nvar s = vec4f(0.0); {held}\nfor (var j = 0; j < 500; j++) {{ s += {name}[j]; }}\nreturn s;\n}}\n",
            table(500, "vec4f")
        )
    };
    for (why, refused, taken) in [
        ("a colour table read eight times", colours("", "TABLE"), colours("var table = TABLE;", "table")),
        ("a loop over 500 points", points("", "TABLE"), points("var table = TABLE;", "table")),
    ] {
        let e = with(&refused).err().unwrap_or_else(|| panic!("{why}: taken"));
        assert!(e.message.contains("var table = TABLE;"), "{why}: {e}");
        with(&taken).unwrap_or_else(|e| panic!("{why}, as told: {e}"));
    }
}

/// A size past 4 GB wraps round to a small one where it is counted in 32 bits.
#[test]
fn a_huge_value_is_not_small() {
    for (declared, used, why) in [
        ("", "var a: array<vec4f, 268435457>; a[0] = vec4f(1.0);", "an array that measures 16 bytes"),
        ("", "var a: array<array<vec4f, 65536>, 4097>; a[0][0] = vec4f(1.0);", "an array of arrays"),
        (
            "struct Big { a: array<vec4f, 268435456>, b: vec4f }\n",
            "var a: Big; a.b = vec4f(1.0);",
            "a struct",
        ),
        (
            "struct Big { a: array<vec4f, 134217728>, b: array<vec4f, 134217728>, c: vec4f }\n",
            "var a: Big; a.c = vec4f(1.0);",
            "a struct whose members add up to it",
        ),
        (
            "struct One { a: array<vec4f, 268435457> }\n",
            "var a: array<One, 2>; a[0].a[0] = vec4f(1.0);",
            "an array of such structs",
        ),
        ("var<private> a: array<vec4f, 268435457>;\n", "a[0] = vec4f(1.0);", "a private one"),
    ] {
        let file = with(&format!("{declared}fn effect(uv: vec2f) -> vec4f {{\n{used}\nreturn sample(uv);\n}}\n"));
        let e = file.err().unwrap_or_else(|| panic!("{why}: taken"));
        assert!(e.message.contains("takes more than"), "{why}: {e}");
    }
}

/// To index a value that is in no variable, the card first copies all of it into one.
#[test]
fn indexing_a_value_costs_a_copy_of_it() {
    let table = format!("const TABLE = array<vec4f, 256>({});\n", vec!["vec4f(1.0)"; 256].join(", "));
    for (code, why) in [
        (
            "var a: array<vec4f, 1024>; let held = a; var s = vec4f(0.0); for (var j = 0; j < 1000; j++) { s += held[j]; }",
            "held by let",
        ),
        ("var s = vec4f(0.0); for (var j = 0; j < 1000; j++) { s += TABLE[j % 256]; }", "a constant"),
    ] {
        let file = with(&format!("{table}fn effect(uv: vec2f) -> vec4f {{\n{code}\nreturn sample(uv) + s;\n}}\n"));
        let e = file.err().unwrap_or_else(|| panic!("{why}: taken"));
        assert!(e.message.contains("operations for one pixel"), "{why}: {e}");
        assert!(
            e.message.starts_with("line 10: ") && e.message.contains("copy it into a var first"),
            "{why}: {e}"
        );
    }
    // Told of also where the function that does it is only called.
    let called = with(&format!("{table}fn pick(j: i32) -> vec4f {{\nreturn TABLE[j];\n}}\nfn effect(uv: vec2f) -> vec4f {{ var s = vec4f(0.0); for (var j = 0; j < 1000; j++) {{ s += pick(j % 256); }} return s; }}\n")).unwrap_err();
    assert!(
        called.message.starts_with("line 10: ") && called.message.contains("copy it into a var first"),
        "{called}"
    );
    // The copies are variables too: five of 16 KB are more than is allowed at once.
    let five: String = (0..5)
        .map(|i| format!("var a{i}: array<vec4f, 1024>; let h{i} = a{i}; s += h{i}[j];\n"))
        .collect();
    let e = body(&format!("let j = i32(uv.x * 9.0); var s = vec4f(0.0);\n{five}")).unwrap_err();
    assert!(e.message.contains("of variables at once"), "{e}");
    let e = body("let j = i32(uv.x * 9.0); var a: array<vec4f, 1024>; var b: array<vec4f, 1024>; let h = a; let g = b; var s = h[j] + g[j] + a[j] + b[j]; let k = a; s += k[j];").unwrap_err();
    assert!(e.message.contains("of variables at once"), "two in variables, three copies: {e}");
    // In a variable of its own it costs what it is.
    with(&format!("{table}fn effect(uv: vec2f) -> vec4f {{\nvar t = TABLE; var s = vec4f(0.0); for (var j = 0; j < 1000; j++) {{ s += t[j % 256]; }}\nreturn sample(uv) + s;\n}}\n")).unwrap();
}

#[test]
fn the_variables_held_at_once_are_capped() {
    // Five arrays of 16 KB: in one function, in private variables, and down a chain of calls.
    let five = "var a: array<vec4f, 1024>; var b: array<vec4f, 1024>; var c: array<vec4f, 1024>; var d: array<vec4f, 1024>; var e: array<vec4f, 1024>; a[0] = b[0] + c[0] + d[0] + e[0];";
    let own = body(five).unwrap_err();
    assert!(own.message.contains("of variables at once"), "{own}");
    let effect = "fn effect(uv: vec2f) -> vec4f { return sample(uv) + last(); }\n";
    let private: String = (0..5).map(|i| format!("var<private> p{i}: array<vec4f, 1024>;\n")).collect();
    let e = with(&format!("{private}fn last() -> vec4f {{ return p0[0]; }}\n{effect}")).unwrap_err();
    assert!(e.message.contains("of variables at once"), "{e}");
    let chain = |n: usize| {
        let first = "fn f0() -> vec4f { var a: array<vec4f, 1024>; return a[0]; }\n".to_string();
        let more: String = (1..n)
            .map(|i| format!("fn f{i}() -> vec4f {{ var a: array<vec4f, 1024>; return a[0] + f{}(); }}\n", i - 1))
            .collect();
        with(&format!("{first}{more}fn last() -> vec4f {{ return f{}(); }}\n{effect}", n - 1))
    };
    chain(3).unwrap();
    assert!(chain(5).unwrap_err().message.contains("of variables at once"));
}

#[test]
fn an_effect_has_nothing_of_its_own_to_bind() {
    let effect = "fn effect(uv: vec2f) -> vec4f { return sample(uv); }\n";
    for (code, says) in [
        ("@group(0) @binding(5) var<storage, read_write> out: array<f32>;\n", "declares no bindings"),
        ("@group(1) @binding(0) var other: texture_2d<f32>;\n", "declares no bindings"),
        ("var<workgroup> shared_one: f32;\n", "declares no bindings"),
        ("@fragment fn main() -> @location(0) vec4f { return vec4f(1.0); }\n", "no entry points"),
        ("override speed: f32 = 1.0;\n", "no overrides"),
        ("var<private> big: array<vec4f, 100000>;\n", "more than"),
        ("fn peek() -> f32 { return tomada_given.size.x; }\n", "Tomada's own"),
    ] {
        let e = with(&format!("{code}{effect}")).expect_err(says);
        assert!(e.message.starts_with("line 8: ") && e.message.contains(says), "{says}: {e}");
    }
}

#[test]
fn a_manifest_says_what_is_wrong_with_it() {
    let effect = "fn effect(uv: vec2f) -> vec4f { return sample(uv); }\n";
    let changed = |from: &str, to: &str| {
        assert!(HEAD.contains(from), "{from}");
        File::parse(&format!("{}{effect}", HEAD.replace(from, to)))
    };
    for (from, to, code, says) in [
        ("\"params\"", "\"soft\": 500, \"params\"", Code::InvalidEffect, "soft is a number"),
        ("\"params\"", "\"soft\": \"amounts\", \"params\"", Code::InvalidEffect, "soft is a number"),
        ("\"params\"", "\"past_edge\": true, \"params\"", Code::InvalidEffect, "past_edge needs reach"),
        (
            "\"filter\", \"inputs\": [\"picture\"]",
            "\"transition\", \"inputs\": [\"picture\", \"time\"]",
            Code::InvalidEffect,
            "it reads progress",
        ),
        ("\"filter\"", "\"transition\", \"reach\": 3", Code::InvalidEffect, "are for filters"),
        ("\"mine\"", "\"Mine\"", Code::InvalidEffect, "a-z"),
        ("\"mine\"", "\"glow\"", Code::InvalidEffect, "Tomada's own"),
        ("\"mine\"", "\"halftone\"", Code::InvalidEffect, "not have yet: blur, dissolve"),
        ("\"version\": \"1\"", "\"version\": \"\"", Code::InvalidEffect, "version"),
        ("\"use_when\": \"u\"", "\"use_when\": \" \"", Code::InvalidEffect, "use_when"),
        ("\"fails_when\": \"f\",", "", Code::InvalidEffect, "fails_when"),
        ("\"filter\"", "\"generator\"", Code::InvalidEffect, "reads no picture"),
        ("\"filter\", \"inputs\": [\"picture\"]", "\"generator\", \"reach\": 3, \"inputs\": []", Code::InvalidEffect, "are for filters"),
        ("[\"picture\"]", "[\"picture\", \"backdrop\"]", Code::Unsupported, "backdrop"),
        ("[\"picture\"]", "[\"time\"]", Code::InvalidEffect, "reads a picture"),
        (
            "[\"picture\"],",
            "[\"picture\"], \"passes\": [{ \"function\": \"effect\" }, { \"function\": \"effect\" }],",
            Code::Unsupported,
            "more than one pass",
        ),
        (
            "[\"picture\"],",
            "[\"picture\"], \"passes\": [{ \"function\": \"effect\", \"size\": \"half\" }],",
            Code::Unsupported,
            "smaller than full",
        ),
        ("\"name\": \"amount\"", "\"name\": \"loop\"", Code::InvalidEffect, "WGSL keeps that word"),
        ("\"default\": 0.5", "\"default\": 2", Code::InvalidEffect, "from 0 to 1"),
        ("\"min\": 0", "\"min\": 3", Code::InvalidEffect, "min must be below max"),
        ("\"unit\": \"fraction\",", "", Code::InvalidEffect, "unit"),
        ("\"label\": \"Amount\",", "\"label\": \"Amount\", \"speed\": 1,", Code::InvalidEffect, "speed"),
    ] {
        let e = changed(from, to).expect_err(to);
        assert!(e.code == code && e.message.contains(says), "{to}: {e}");
    }
    let file = changed(
        "\"type\": \"number\", \"label\": \"Amount\", \"unit\": \"fraction\", \"min\": 0, \"max\": 1, \"default\": 0.5",
        "\"type\": \"colour\", \"label\": \"Tint\", \"default\": \"#FF8000\"",
    )
    .unwrap();
    assert!(matches!(&file.manifest.params[0], Param::Color { default, .. } if default.to_string() == "#ff8000"));
    assert!(
        changed("\"version\"", &format!("\"derived_from\": \"{}\", \"version\"", "x".repeat(MAX_SOURCE_BYTES)))
            .unwrap_err()
            .message
            .contains("bytes")
    );
}

/// A project from before effect files keeps its state, its hashes and its
/// stored operations: a blur is written exactly as it always was.
#[test]
fn a_blur_is_stored_as_it_was() {
    use crate::contract::{Effect, Keyframes, Op};
    let state = r#"{"id":"fx1","effect":"blur","radius":12.0}"#;
    let bypassed = r#"{"id":"fx2","effect":"blur","radius":0.0,"bypass":true}"#;
    for text in [state, bypassed] {
        assert_eq!(serde_json::to_string(&serde_json::from_str::<Effect>(text).unwrap()).unwrap(), text);
    }
    let lane = r#"{"property":"effect","effect":"fx1","param":"radius","keys":[{"at":"6/5","value":12.0,"ease":"linear"}]}"#;
    assert_eq!(serde_json::to_string(&serde_json::from_str::<Keyframes>(lane).unwrap()).unwrap(), lane);
    for op in [
        r#"{"op":"add_effect","clip":"a","effect":"blur","radius":12.0,"id":"fx1","index":0}"#,
        r#"{"op":"update_effect","clip":"a","id":"fx1","radius":8.0,"bypass":false,"index":1}"#,
        r#"{"op":"set_keyframe","clip":"a","property":"effect","effect":"fx1","param":"radius","at":"1","value":3.0,"ease":"smooth"}"#,
    ] {
        assert_eq!(serde_json::to_string(&serde_json::from_str::<Op>(op).unwrap()).unwrap(), op);
    }
}

/// Were a loop to get past every check, it still ends as it runs. On a
/// processor only: with nothing but the budget to stop it, no card is risked.
#[test]
fn a_budget_ends_a_loop_the_checks_never_saw() {
    use crate::effects::look::{Look, Place};
    let mut renderer = crate::render::Renderer::new().unwrap();
    if !renderer.adapter().software {
        return eprintln!("skipped: not on a graphics card");
    }
    let picture = strip::test_picture(32, 18);
    let mut draw = |code: &str, turns: u32| {
        let file = File::parse_on_a_budget(&format!("{HEAD}{code}"), turns).unwrap_or_else(|e| panic!("{code}: {e}"));
        let look = Look::new(std::sync::Arc::new(file), &EffectParams::new(), 0.0, "x");
        renderer.look_raw(&picture, None, &look, &Place::whole(32, 18)).unwrap().pixels
    };
    let end = "return sample(uv);\n}\n";
    for (code, why) in [
        ("fn effect(uv: vec2f) -> vec4f { var x = uv.x; loop { x = fract(x * 1.7 + 0.1); if (x > 2.0) { break; } } return vec4f(x); }\n".to_string(), "no end at all"),
        (format!("fn effect(uv: vec2f) -> vec4f {{ var i = 0; let go = i < 10; for (; go; i++) {{ }}\n{end}"), "a condition worked out once"),
        (format!("fn effect(uv: vec2f) -> vec4f {{ for (var i = 0; i < 10; i++) {{ i = 0; continue; }}\n{end}"), "always going on"),
        (format!("fn turned(v: f32) -> f32 {{ var x = v; loop {{ x = fract(x + 0.1); if (x > 2.0) {{ break; }} }} return x; }}\nfn effect(uv: vec2f) -> vec4f {{ let x = turned(uv.x);\n{end}"), "in a function it calls"),
        (format!("fn effect(uv: vec2f) -> vec4f {{ loop {{ loop {{ if (uv.x > 3.0) {{ break; }} }} if (uv.x > 3.0) {{ break; }} }}\n{end}"), "one inside another"),
        // Ends a compiler can count to, far beyond the budget: it must not take them for the only ones.
        (format!("fn effect(uv: vec2f) -> vec4f {{ var c = 0.0; for (var i = 0; i < 100000; i++) {{ c += 0.1; }} if (c < 0.0) {{ return vec4f(c); }}\n{end}"), "a count that is too far"),
        (format!("fn effect(uv: vec2f) -> vec4f {{ var i = 0; var c = 0.0; loop {{ i++; c += 0.1; if (i == 1000000) {{ break; }} }} if (c < 0.0) {{ return vec4f(c); }}\n{end}"), "a count to one value"),
    ] {
        let pixels = draw(&code, 5000);
        assert!(pixels.iter().all(|p| *p == [1.0, 0.0, 1.0, check::SPENT]), "{why}: {:?}", pixels[0]);
    }
    // What ends by itself is not touched: the same pixels on a tight budget and a wide one.
    let honest = "fn effect(uv: vec2f) -> vec4f { var c = vec4f(0.0); for (var i = 0; i < 40; i++) { c += sample(uv + vec2f(f32(i), 0.0) / size) / 40.0; } return c; }\n";
    assert!(draw(honest, 42) == draw(honest, 1_000_000) && draw(honest, 42)[0][3] > 0.9);
    // What passes the checks has room to spare, with every loop at its longest, in loops and functions.
    let nested = "fn inner(uv: vec2f) -> vec4f { var c = vec4f(0.0); for (var i = 0; i < 9; i++) { for (var j = 8; j >= 0; j--) { c += vec4f(1.0 / 324.0); } } return c; }\nfn effect(uv: vec2f) -> vec4f { var c = vec4f(0.0); for (var k = 0; k < 4; k++) { c += inner(uv); } c += blur(uv, 3.0) * 0.0; return c; }\n";
    let look = Look::new(std::sync::Arc::new(with(nested).unwrap()), &EffectParams::new(), 0.0, "x");
    let pixels = renderer.look_raw(&picture, None, &look, &Place::whole(32, 18)).unwrap();
    assert!(pixels.pixels.iter().all(|p| (p[0] - 1.0).abs() < 0.001));
}

/// Noise that belongs to a layer stays on it while the ink grows, as a counter
/// does, and with it the part of the canvas that is drawn.
#[test]
fn a_pixel_of_a_layer_is_the_same_in_any_window() {
    use crate::contract::Rect;
    use crate::effects::look::{Look, Place, Step};
    use crate::render::{Group, Looks, Paint, Renderer};
    use crate::text::Shape;
    let code = format!(
        "{}fn effect(uv: vec2f) -> vec4f {{\n    let c = sample(uv);\n    return vec4f(random(uv * size), random(uv * size * 3.1), blur(uv, 3.0).a, 1.0) * c.a;\n}}\n",
        HEAD.replacen("\"params\"", "\"reach\": 5, \"params\"", 1)
    );
    let file = std::sync::Arc::new(File::parse(&code).unwrap());
    let shape = |x0: f64, y0: f64, x1: f64, y1: f64| Shape {
        segs: vec![[x1, y0, x1, y1], [x0, y1, x0, y0]],
        bounds: Rect { x0, y0, x1, y1 },
    };
    let ink = shape(700.0, 300.0, 760.0, 340.0);
    let others = [
        shape(790.0, 300.0, 800.0, 340.0),
        shape(613.0, 291.0, 620.0, 340.0),
        shape(3.0, 11.0, 9.0, 340.0),
    ];
    let mut renderer = Renderer::new().unwrap();
    for map in [[1.0, 0.0, 0.0, 1.0, 613.37, 271.913], [1.31, 0.42, -0.42, 1.31, 655.123, 201.77]] {
        let mut draw = |more: Option<&Shape>| {
            let look = Look::new(file.clone(), &EffectParams::new(), 0.0, "x");
            let place = Place::layer(
                Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 180.0,
                    y1: 60.0,
                },
                map,
            );
            let looks = Some(Looks {
                steps: vec![Step::Look(look)],
                place,
                fade: 1.0,
                blend: Default::default(),
            });
            let paints = [Some(&ink), more]
                .into_iter()
                .flatten()
                .map(|s| Paint {
                    shapes: vec![s],
                    color: [1.0; 4],
                    even_odd: false,
                    ..Default::default()
                })
                .collect();
            let rgb = renderer
                .render(
                    1000,
                    400,
                    None,
                    &[],
                    &[Group {
                        paints,
                        blur: 0.0,
                        over: 0,
                        looks,
                        smear: Vec::new(),
                        sheet: None,
                        solid: None,
                    }],
                )
                .unwrap();
            (300..340)
                .flat_map(|y| rgb[(y * 1000 + 700) * 3..(y * 1000 + 757) * 3].to_vec())
                .collect::<Vec<u8>>()
        };
        let alone = draw(None);
        assert!(alone.chunks_exact(3).collect::<std::collections::HashSet<_>>().len() > 1000, "noise");
        for (i, other) in others.iter().enumerate() {
            let with = draw(Some(other));
            let changed = alone.iter().zip(&with).filter(|(a, b)| a != b).count();
            assert_eq!(changed, 0, "with {i}, {map:?}");
        }
    }
}

/// Only a loop that can be seen to end at a glance goes without the count.
/// Each of the others misses by one thing.
#[test]
fn a_loop_goes_uncounted_only_when_it_plainly_ends() {
    let counted = |code: &str| {
        let file = File::parse_on_a_budget(&format!("{HEAD}{code}"), 100).unwrap_or_else(|e| panic!("{code}: {e}"));
        file.counted
    };
    let body = |code: &str| {
        format!("const END = 9;\nfn bump(p: ptr<function, i32>) {{ *p = 0; }}\nvar<private> g: i32;\nfn effect(uv: vec2f) -> vec4f {{ var x = 0.0; let n = i32(params.amount * 9.0);\n{code}\nreturn sample(uv) + x * 0.0; }}\n")
    };
    for fits in [
        "for (var i = 0; i < 9; i++) { x += 0.1; }",
        "for (var i = 0u; i <= 9u; i += 3u) { if (x > 0.5) { continue; } x += f32(i); }",
        "for (var i = 9; i > 0; i--) { x += 0.1; if (x > params.amount) { break; } }",
        "for (var i = -9; i < END; i += 2) { x += f32(i) * 0.1; }",
        "for (var i = 2147483640; i < 2147483647; i++) { x += 0.1; }",
        "for (var j = 0; j < 9; j++) { for (var i = 0; i < 9; i++) { x += f32(i * j); } }",
        "for (var i = 0; i < 1024; i++) { x += 0.1; }",
        "x = blur(uv, 3.0).a;",
        "var w = array<f32, 3>(0.1, 0.2, 0.3); for (var i = 0; i < 3; i++) { x += w[i]; }",
    ] {
        assert_eq!(counted(&body(fits)), 0, "{fits}");
    }
    for (misses, why) in [
        ("for (var i = 0.0; i < 9.0; i += 1.0) { x += 0.1; }", "not a whole number"),
        ("for (var i = n; i < 9; i++) { x += 0.1; }", "a start worked out"),
        ("var i = 0; i = n; for (; i < 9; i++) { x += 0.1; }", "a start stored that is worked out"),
        ("var i = 0; i = 1; x = 0.2; for (; i < 9; i++) { x += 0.1; }", "a start stored earlier"),
        ("for (var i = 0; i < n; i++) { x += 0.1; }", "an end worked out"),
        ("for (var i = 0; i < 9; i += n) { x += 0.1; }", "a step worked out"),
        ("for (var i = 0; i < 9; i += 0) { x += 0.1; }", "no step"),
        ("for (var i = 0; i < 9; i += -1) { x += 0.1; }", "a step below 0"),
        ("for (var i = 0; i < 9; i--) { x += 0.1; }", "away from the end"),
        ("for (var i = 9; i > 0; i++) { x += 0.1; }", "away from an end below"),
        ("for (var i = 0; i != 9; i += 2) { x += 0.1; }", "an end it can step over"),
        ("for (var i = 0; i < 9; i *= 2) { x += 0.1; }", "a step that is no step"),
        ("for (var i = 0; i < 9; i = 1 - i) { x += 0.1; }", "taken from a constant"),
        ("for (var i = 0; i <= 2147483647; i += 1048576000) { x += 0.1; }", "wraps past the largest"),
        ("for (var i = 9u; i >= 0u; i--) { x += 0.1; }", "wraps below 0"),
        ("for (var i = 0; i < 1025; i++) { x += 0.1; }", "too many turns"),
        ("for (var i = 0; i < 9 || x < 5.0; i++) { x += 0.1; }", "another way to go on"),
        ("for (var i = 0; i < 9 && x < 5.0; i++) { x += 0.1; }", "more in the condition"),
        ("var i = 0; let go = i < 9; for (; go; i++) { x += 0.1; }", "a condition worked out once"),
        ("var i = 0; let was = i; for (; was < 9; i++) { x += 0.1; }", "read before the loop"),
        (
            "var i = 0; let was = i; for (; i < 9; i = was + 1) { x += 0.1; }",
            "stepped from a read before the loop",
        ),
        ("for (var i = 0; i < 9; i++) { i = 0; }", "stored to in the body"),
        ("for (var i = 0; i < 9; i++) { if (x > 5.0) { i -= 1; } }", "stored to in a branch"),
        (
            "for (var i = 0; i < 9; i++) { for (var j = 0; j < 9; j++) { i = 0; } }",
            "stored to in a loop inside",
        ),
        ("for (var i = 0; i < 9; i++) { let p = &i; *p = 0; }", "stored to through a pointer"),
        ("for (var i = 0; i < 9; i++) { bump(&i); }", "handed on as a pointer"),
        ("var j = 0; for (var i = 0; i < 9; j++) { x += 0.1; }", "another one is stepped"),
        ("g = 0; for (; g < 9; g++) { x += 0.1; }", "a variable others can reach"),
        ("var v = vec2i(0, 0); for (; v.x < 9; v.x++) { x += 0.1; }", "part of a variable"),
        ("var i = 0; loop { if (i >= 9) { break; } i++; }", "another shape"),
        (
            "var i = 0; loop { if (i < 9) {} else { break; } x += 0.1; continuing { i++; x += 0.1; } }",
            "more than the step at the end",
        ),
        (
            "var i = 0; loop { x += 0.1; if (i < 9) {} else { break; } continuing { i++; } }",
            "something before the condition",
        ),
        ("var i = 0; while (i < 9) { i++; }", "a while"),
        (
            "var i = 0; loop { if (i < 9) {} else { break; } continuing { i++; break if x > 5.0; } }",
            "two ends",
        ),
        ("for (var i = 0; ; i++) { x += 0.1; if (i > 9) { break; } }", "no condition"),
    ] {
        assert_eq!(counted(&body(misses)), 1, "{why}: {misses}");
    }
    // Its turns still count for the loop round it.
    let nest = |turns: u32| {
        body(&format!(
            "for (var j = 0.0; j < 100.0; j += 1.0) {{ for (var i = 0; i < {turns}; i++) {{ x += 0.1; }} }}"
        ))
    };
    let (few, many) = (with(&nest(5)).unwrap(), with(&nest(50)).unwrap());
    assert!(few.counted == 1 && many.counted == 1 && many.turns > few.turns * 5 && many.work > few.work * 5);
}

#[test]
fn samples_are_for_generators_and_count_as_work() {
    let made = |more: &str, kind: &str, code: &str| {
        let inputs = if kind == "generator" { "" } else { "\"picture\"" };
        File::parse(&format!("/* tomada effect\n{{ \"name\": \"mine\", \"version\": \"1\", \"description\": \"d\", \"use_when\": \"u\", \"fails_when\": \"f\", \"kind\": \"{kind}\", \"inputs\": [{inputs}]{more} }}\n*/\n{code}"))
    };
    let code = "fn effect(uv: vec2f) -> vec4f { var c = 0.0; for (var i = 0; i < 100; i++) { c += noise(uv * f32(i)); } return vec4f(c); }\n";
    let (one, four) = (made("", "generator", code).unwrap(), made(", \"samples\": 4", "generator", code).unwrap());
    let times = four.work as f64 / one.work as f64;
    assert!((3.8..4.2).contains(&times), "{times}");
    // One without is made as ever: nothing of this is in it, and its manifest does not say so.
    let functions = |f: &File| f.module.functions.iter().filter(|(_, f)| f.name.as_deref() == Some("tomada_many")).count();
    assert_eq!((functions(&one), functions(&four)), (0, 1));
    assert!(!serde_json::to_string(&one.manifest).unwrap().contains("samples"));
    for (more, kind, code, says) in [
        (", \"samples\": 4", "filter", code, "for generators"),
        (", \"samples\": 8", "generator", code, "samples is 4"),
        (", \"samples\": 0", "generator", code, "samples is 4"),
        (", \"samples\": 4", "generator", "var<private> last: f32;\nfn effect(uv: vec2f) -> vec4f { last += 1.0; return vec4f(last); }\n", "no var<private>"),
        (", \"samples\": 4", "generator", "fn effect(uv: vec2f) -> vec4f { var c = 0.0; for (var i = 0; i < 1000; i++) { c += noise(uv * f32(i)) + noise(uv.yx * f32(i)); } return vec4f(c); }\n", "operations for one pixel"),
    ] {
        let e = made(more, kind, code).unwrap_err();
        assert!(e.message.contains(says), "{says}: {e}");
    }
    made("", "generator", "var<private> last: f32;\nfn effect(uv: vec2f) -> vec4f { last += 1.0; return vec4f(last); }\n").unwrap();
}
