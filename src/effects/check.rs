//! What an author's WGSL must be before any card sees it: valid, without
//! bindings of its own, and sure to end. The author's text comes first in
//! the finished code, so a line number in it is a line number in the file.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use wgpu::naga::proc::TypeResolution;
use wgpu::naga::valid::{FunctionInfo, ModuleInfo};
use wgpu::naga::{
    self, AddressSpace, Arena, BinaryOperator, Block, Expression, Function, Handle, Literal, LocalVariable, MathFunction, Module, Range, ScalarKind, Span,
    Statement, TypeInner, VectorSize,
};

use super::file::{at_line, wrong, Input, Kind, Manifest, Param};
use super::{MAX_HELD_BYTES, MAX_NESTED, MAX_STEPS, MAX_VARIABLE_BYTES, MAX_WORK};
use crate::contract::{Error, Result};

const PRELUDE: &str = include_str!("prelude.wgsl");

pub struct Checked {
    pub module: Module,
    pub work: u64,
    /// The turns all loops together may take as they run.
    pub turns: u32,
    /// How many of the loops count them.
    pub counted: usize,
}

/// What keeps an effect from running for ever.
#[derive(Clone, Copy)]
pub enum Guard {
    /// The checks, and the budget should they miss something.
    Whole,
    /// Only a budget of this many turns. For its own tests.
    Budget(u32),
    /// Neither. For the test of the time limit.
    None,
}

/// For a file that takes the camera of a scene: the camera, and the way between the picture and the scene.
const CAMERA: &str = "struct tomada_Camera { eye: vec3f, at: vec3f, right: vec3f, up: vec3f, forward: vec3f, fov: f32 };
var<private> camera: tomada_Camera;
// The direction, one long, in which uv lies as the camera sees it.
fn ray(uv: vec2f) -> vec3f {
    let p = (uv * 2.0 - vec2f(1.0, 1.0)) * vec2f(size.x / size.y, -1.0) * tomada_given.camera[1].w;
    return normalize(camera.forward + camera.right * p.x + camera.up * p.y);
}
// Where a place of the scene is seen: its uv, and how far in front of the camera it is. Behind it that is below 0.
fn seen(place: vec3f) -> vec3f {
    let d = place - camera.eye;
    let z = dot(d, camera.forward);
    let w = tomada_given.camera[1].w * select(z, 1.0e-6, abs(z) < 1.0e-6);
    return vec3f(0.5 + 0.5 * dot(d, camera.right) / (w * size.x / size.y), 0.5 - 0.5 * dot(d, camera.up) / w, z);
}
";

/// What Tomada adds below the author's text: the bindings, what the inputs
/// declare, the parameters and the helpers.
fn added(m: &Manifest) -> String {
    let mut out = String::from("\n");
    let _ = writeln!(
        out,
        "struct tomada_Given {{ size: vec4f, clock: vec4f, there: vec4f, back: vec4f, at: vec4f, corner: vec4f, {}values: array<vec4f, {}> }};",
        if m.takes(Input::Camera) { "camera: array<vec4f, 5>, " } else { "" },
        m.params.len().max(1)
    );
    out.push_str("@group(0) @binding(0) var<uniform> tomada_given: tomada_Given;\n@group(0) @binding(1) var tomada_picture: texture_2d<f32>;\n");
    // What is left of the turns all loops together may take. See `on_a_budget`.
    out.push_str("var<private> tomada_turns: u32;\n");
    out.push_str("var<private> size: vec2f;\n");
    for (input, name) in [(Input::Time, "time"), (Input::Seed, "seed")] {
        if m.takes(input) {
            let _ = writeln!(out, "var<private> {name}: f32;");
        }
    }
    if m.takes(Input::Camera) {
        out.push_str(CAMERA);
    }
    if !m.params.is_empty() {
        out.push_str("struct tomada_Params {");
        for p in &m.params {
            let kind = match p {
                Param::Number { .. } => "f32",
                Param::Color { .. } => "vec3f",
                Param::Point { .. } => "vec2f",
                Param::Toggle { .. } => "bool",
                Param::Choice { .. } => "u32",
            };
            let _ = write!(out, " {}: {kind},", p.name());
        }
        out.push_str(" };\nvar<private> params: tomada_Params;\n");
    }
    for p in &m.params {
        if let Param::Choice { name, choices, .. } = p {
            for (i, choice) in choices.iter().enumerate() {
                let _ = writeln!(out, "const {}: u32 = {i}u;", format!("{name}_{choice}").to_ascii_uppercase());
            }
        }
    }
    out.push_str(PRELUDE);
    // The second picture, read as the first is.
    let second = |out: &mut String, name: &str| {
        let sample = PRELUDE.find("fn sample(").map(|i| &PRELUDE[i..]).expect("sample is there");
        let sample = &sample[..sample.find("\n}\n").expect("and ends") + 3];
        out.push_str("@group(0) @binding(3) var tomada_second: texture_2d<f32>;\n");
        out.push_str(&sample.replace("fn sample(", &format!("fn {name}(")).replace("tomada_picture", "tomada_second"));
    };
    if m.kind == Kind::Transition {
        out.push_str("var<private> progress: f32;\nfn before(uv: vec2f) -> vec4f {\n    return sample(uv);\n}\n");
        second(&mut out, "after");
    } else if m.soft.is_some() {
        second(&mut out, "soft");
    }
    out
}

/// A generator asked at four places of a pixel, which are the same in every frame: their mean, as much of each colour as
/// there is of it. In a draft it is asked in the middle, as one that takes one sample is. `ready`: what fills Tomada's own
/// values, which the function may have changed: each sample finds them as the first did. What is no number is 0, but for
/// `raw`, where whoever tests the file is told.
fn many(function: &str, ready: &str) -> String {
    format!(
        "}}
fn tomada_again() {{
{ready}}}
fn tomada_many(at: vec2f, raw: bool) -> vec4f {{
    let m = tomada_given.back;
    let middle = round(at - vec2f(0.5, 0.5) + tomada_given.corner.xy) + vec2f(0.5, 0.5) - tomada_given.at.xy;
    var places = array<vec2f, 4>(vec2f(-0.125, -0.375), vec2f(0.375, -0.125), vec2f(-0.375, 0.125), vec2f(0.125, 0.375));
    var sum = vec4f(0.0);
    for (var i = 0; i < 4; i++) {{
        if (i > 0) {{
            tomada_again();
        }}
        let p = middle + places[i] * (1.0 - tomada_given.at.w);
        let c = {function}(vec2f(m.x * p.x + m.z * p.y, m.y * p.x + m.w * p.y) / size);
        if (tomada_given.at.w > 0.5 || (raw && !all(c - c == vec4f(0.0)))) {{
            return c;
        }}
        let whole = vec4f(tomada_finite(c.r), tomada_finite(c.g), tomada_finite(c.b), tomada_finite(c.a));
        sum += premultiply(clamp(whole, vec4f(0.0), vec4f(1.0))) * 0.25;
    }}
    return unpremultiply(sum);
"
    )
}

/// The entry points, once the author's function is known to be there:
/// `tomada_draw` for drawing, `tomada_tell`, which also notes down when a loop
/// spent its budget, and `tomada_raw`, whose values are as the function
/// returned them, for testing.
fn entries(m: &Manifest) -> String {
    let mut out = String::from("fn tomada_uv(at: vec2f) -> vec2f {\n    let m = tomada_given.back;\n    let p = round(at - vec2f(0.5, 0.5) + tomada_given.corner.xy) + vec2f(0.5, 0.5) - tomada_given.at.xy;\n    return vec2f(m.x * p.x + m.z * p.y, m.y * p.x + m.w * p.y) / size;\n}\nfn tomada_ready() {\n    size = tomada_given.size.xy;\n    tomada_turns = u32(tomada_given.at.z);\n");
    if m.takes(Input::Time) {
        out.push_str("    time = tomada_given.clock.x;\n");
    }
    if m.kind == Kind::Transition {
        out.push_str("    progress = tomada_given.clock.x;\n");
    }
    if m.takes(Input::Seed) {
        out.push_str("    seed = tomada_given.clock.y;\n");
    }
    if m.takes(Input::Camera) {
        for (i, name) in ["eye", "at", "right", "up", "forward"].iter().enumerate() {
            let _ = writeln!(out, "    camera.{name} = tomada_given.camera[{i}].xyz;");
        }
        out.push_str("    camera.fov = tomada_given.camera[0].w;\n");
    }
    for (i, p) in m.params.iter().enumerate() {
        let slot = format!("tomada_given.values[{i}]");
        let value = match p {
            Param::Number { .. } => format!("{slot}.x"),
            Param::Color { .. } => format!("{slot}.rgb"),
            Param::Point { .. } => format!("{slot}.xy"),
            Param::Toggle { .. } => format!("{slot}.x > 0.5"),
            Param::Choice { .. } => format!("u32({slot}.x)"),
        };
        let _ = writeln!(out, "    params.{} = {value};", p.name());
    }
    let function = &m.passes[0].function;
    // All that `tomada_ready` does but for the turns, which the samples share.
    let ready: String = out.split_once("fn tomada_ready() {\n").map_or("", |(_, r)| r).lines().filter(|l| !l.contains("tomada_turns")).fold(String::new(), |all, l| all + l + "\n");
    // What a generator makes lies over what it is put on: an empty layer, or a picture.
    let made = match m.kind {
        Kind::Generator => {
            out.push_str("}\nfn tomada_over(c: vec4f, below: vec4f) -> vec4f {\n    if (!all(c - c == vec4f(0.0))) {\n        return c;\n    }\n    let top = clamp(c, vec4f(0.0), vec4f(1.0));\n    return unpremultiply(premultiply(top) + premultiply(below) * (1.0 - top.a));\n");
            let one = format!("{function}(tomada_uv(at.xy))");
            let drawn = if m.samples > 1 { "tomada_many(at.xy, false)" } else { one.as_str() };
            if m.samples > 1 {
                out.push_str(&many(function, &ready));
            }
            format!("tomada_over({drawn}, sample(tomada_uv(at.xy)))")
        }
        _ => format!("{function}(tomada_uv(at.xy))"),
    };
    let told = made.replace("tomada_many(at.xy, false)", "tomada_many(at.xy, true)");
    let _ = write!(
        out,
        "}}
fn tomada_done(c: vec4f) -> vec4f {{
    if (tomada_turns == 0u) {{
        return vec4f(1.0, 0.0, 1.0, 1.0);
    }}
    let whole = vec4f(tomada_finite(c.r), tomada_finite(c.g), tomada_finite(c.b), tomada_finite(c.a));
    return premultiply(clamp(whole, vec4f(0.0), vec4f(1.0)));
}}
@fragment
fn tomada_draw(@builtin(position) at: vec4f) -> @location(0) vec4f {{
    tomada_ready();
    return tomada_done({made});
}}
@group(0) @binding(2) var<storage, read_write> tomada_spent: array<atomic<u32>, {TELLERS}>;
@fragment
fn tomada_tell(@builtin(position) at: vec4f) -> @location(0) vec4f {{
    tomada_ready();
    let c = {made};
    if (tomada_turns == 0u) {{
        atomicStore(&tomada_spent[u32(tomada_given.clock.w)], 1u);
    }}
    return tomada_done(c);
}}
@fragment
fn tomada_raw(@builtin(position) at: vec4f) -> @location(0) vec4f {{
    tomada_ready();
    var c = {told};
    if (tomada_turns == 0u) {{
        return vec4f(1.0, 0.0, 1.0, {SPENT:?});
    }}
    if (c.a == {SPENT:?}) {{
        c.a = {SPENT:?} + 1.0;
    }}
    return c;
}}
"
    );
    out
}

/// Check the author's text and finish it.
pub fn check(source: &str, m: &Manifest, guard: Guard) -> Result<Checked> {
    if let Some((line, _)) = source.lines().enumerate().find(|(_, l)| l.contains("tomada_")) {
        return Err(at_line(
            source,
            line + 1,
            "names with tomada_ in them are Tomada's own; use the helpers, such as sample(uv)",
        ));
    }
    let mut wgsl = source.to_string() + &added(m);
    let author = Author { source, module_text: &wgsl, m };
    let module = naga::front::wgsl::parse_str(&wgsl).map_err(|e| author.unread(&e))?;
    author.nothing_of_its_own(&module)?;
    author.function(&module, &m.passes[0].function)?;

    wgsl.push_str(&entries(m));
    let author = Author { source, module_text: &wgsl, m };
    let mut module = naga::front::wgsl::parse_str(&wgsl).map_err(|e| author.unread(&e))?;
    let mut validator = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty());
    let info = validator.validate(&module).map_err(|e| {
        // Each error wraps the next, from the function in; the innermost says what is wrong.
        let mut cause: &dyn std::error::Error = e.as_inner();
        while let Some(next) = cause.source() {
            cause = next;
        }
        // And the shortest piece of code named is where.
        let mut spans: Vec<Span> = e.spans().map(|(span, _)| *span).collect();
        spans.sort_by_key(|s| s.to_range().map_or(usize::MAX, |r| r.len()));
        author.at(&spans, &in_wgsl(cause.to_string()))
    })?;
    let (work, turns) = match guard {
        Guard::Whole => {
            let cost = author.work(&module, &info)?;
            // Room to spare: an effect that passed never gets near the end of it.
            (cost.work, Some(cost.turns.saturating_mul(2).saturating_add(64).min(u32::MAX as u64) as u32))
        }
        Guard::Budget(turns) => (0, Some(turns)),
        Guard::None => (0, None),
    };
    let mut counted = 0;
    if turns.is_some() {
        counted = on_a_budget(&mut module);
        let again = validator.validate(&module);
        again.map_err(|e| wrong(format!("the code cannot be given a turn budget: {}", e.as_inner())))?;
    }
    Ok(Checked {
        module,
        work,
        turns: turns.unwrap_or(1),
        counted,
    })
}

/// How many effect files of a frame are told apart when one spends its budget;
/// the last place is for all that are left.
pub const TELLERS: usize = 64;

/// The alpha `tomada_raw` gives a pixel whose loops spent their budget.
/// Drawn, such a pixel is magenta. No other pixel has it.
pub const SPENT: f32 = -1000.0;

/// Make every loop of every function, but one that [`plainly`] ends, take one from a common budget at each
/// turn, and end when there is none. Whatever the checks believe of a loop,
/// this is what the card does. Returns how many loops do.
///
/// The driver's compiler must not see through it. Mesa counts the turns of a
/// loop with an end it understands, and then drops its other ends; with a plain
/// `left - 1` it dropped this one. So what is left is taken by a `min`, which
/// is no step it knows, and the budget itself comes with the values.
fn on_a_budget(module: &mut Module) -> usize {
    let budget = module
        .global_variables
        .iter()
        .find(|(_, v)| v.name.as_deref() == Some("tomada_turns"))
        .map(|(h, _)| h)
        .expect("Tomada declared it");
    let mut counted = 0;
    let constants = Constants {
        constants: &module.constants,
        values: &module.global_expressions,
    };
    let functions = module.functions.iter_mut().map(|(_, f)| f);
    for f in functions.chain(module.entry_points.iter_mut().map(|e| &mut e.function)) {
        let mut free = HashSet::new();
        plainly(f, &constants, &f.body, &mut free);
        let mut add = |e| f.expressions.append(e, Span::UNDEFINED);
        let left = add(Expression::GlobalVariable(budget));
        let none = add(Expression::Literal(Literal::U32(0)));
        let one = add(Expression::Literal(Literal::U32(1)));
        let mut body = std::mem::take(&mut f.body);
        let mut down = CountDown {
            expressions: &mut f.expressions,
            left,
            none,
            one,
            free,
            counted: 0,
        };
        down.block(&mut body);
        counted += down.counted;
        f.body = body;
    }
    counted
}

struct Constants<'a> {
    constants: &'a Arena<naga::Constant>,
    values: &'a Arena<Expression>,
}

/// Find the loops of a block that plainly end, each by the variable it counts
/// with. They keep no count, which would stop a card's compiler from writing
/// out a short loop turn by turn: that cost up to twenty times the time.
///
/// A loop is one of them only if ALL of this can be read straight off it.
/// Nothing is followed or worked out; whatever does not fit is counted.
///
/// 1. It counts with one variable of the function, an i32 or a u32.
/// 2. That starts at a constant: stored by the statement right before the
///    loop, or else its first value.
/// 3. Each turn begins `if (i < END) {} else { break; }`, with `<` or `<=`
///    going up and `>` or `>=` going down, END a constant, and nothing else in
///    the condition. `i` is read there and then.
/// 4. Each turn ends with `i = i + STEP`, or `-` going down, STEP a constant
///    above 0, and nothing else. `i` is read there and then.
/// 5. No other statement stores to `i`, and nothing holds or is handed a
///    pointer to it or into it: it is only ever read.
/// 6. With these numbers it takes at most [`MAX_STEPS`] turns, and `i` stays
///    within its type up to and with the last step.
fn plainly(f: &Function, constants: &Constants, block: &Block, found: &mut HashSet<Handle<LocalVariable>>) {
    for (i, statement) in block.iter().enumerate() {
        match statement {
            Statement::Block(inner) => plainly(f, constants, inner, found),
            Statement::If { accept, reject, .. } => {
                plainly(f, constants, accept, found);
                plainly(f, constants, reject, found);
            }
            Statement::Switch { cases, .. } => cases.iter().for_each(|c| plainly(f, constants, &c.body, found)),
            Statement::Loop { body, continuing, break_if } => {
                plainly(f, constants, body, found);
                plainly(f, constants, continuing, found);
                let before = i.checked_sub(1).map(|i| &block[i]);
                found.extend(plain(f, constants, before, body, continuing).filter(|_| break_if.is_none()));
            }
            _ => {}
        }
    }
}

/// The values worked out at the very start of a block, and its statements after that.
fn opening(block: &Block) -> (Vec<Handle<Expression>>, &[Statement]) {
    let first = block.iter().take_while(|s| matches!(s, Statement::Emit(_))).count();
    let made = block[..first]
        .iter()
        .filter_map(|s| if let Statement::Emit(range) = s { Some(range.clone()) } else { None });
    (made.flatten().collect(), &block[first..])
}

/// The variable of a loop that fits the list of [`plainly`].
fn plain(f: &Function, constants: &Constants, before: Option<&Statement>, body: &Block, continuing: &Block) -> Option<Handle<LocalVariable>> {
    // A constant of a type, 1 for i32 and 2 for u32.
    let constant = |e: Handle<Expression>| {
        let e = match f.expressions[e] {
            Expression::Constant(c) => &constants.values[constants.constants[c].init],
            ref e => e,
        };
        match *e {
            Expression::Literal(Literal::I32(v)) => Some((1, v as i64)),
            Expression::Literal(Literal::U32(v)) => Some((2, v as i64)),
            _ => None,
        }
    };
    // 4: the end of a turn.
    let (emitted, [Statement::Store { pointer, value }]) = opening(continuing) else {
        return None;
    };
    let (pointer, value) = (*pointer, *value);
    let Expression::LocalVariable(v) = f.expressions[pointer] else { return None };
    let reads = |e: Handle<Expression>, emitted: &[Handle<Expression>]| {
        emitted.contains(&e)
            && matches!(f.expressions[e], Expression::Load { pointer } if matches!(f.expressions[pointer], Expression::LocalVariable(of) if of == v))
    };
    let (up, step) = match f.expressions[value] {
        Expression::Binary {
            op: op @ (BinaryOperator::Add | BinaryOperator::Subtract),
            left,
            right,
        } if reads(left, &emitted) && emitted.contains(&value) => (op == BinaryOperator::Add, constant(right)?),
        _ => return None,
    };
    // 3: the start of a turn.
    let (emitted, [Statement::If { condition, accept, reject }, ..]) = opening(body) else {
        return None;
    };
    let condition = *condition;
    if !accept.is_empty() || !matches!(reject[..], [Statement::Break]) || !emitted.contains(&condition) {
        return None;
    }
    let (with_end, end) = match f.expressions[condition] {
        Expression::Binary { op, left, right } if reads(left, &emitted) => match (op, up) {
            (BinaryOperator::Less, true) | (BinaryOperator::Greater, false) => (false, constant(right)?),
            (BinaryOperator::LessEqual, true) | (BinaryOperator::GreaterEqual, false) => (true, constant(right)?),
            _ => return None,
        },
        _ => return None,
    };
    // 2: where it starts.
    let (stores, start) = match before {
        Some(Statement::Store { pointer, value }) if matches!(f.expressions[*pointer], Expression::LocalVariable(of) if of == v) => (2, constant(*value)?),
        _ => (1, constant(f.local_variables[v].init?)?),
    };
    // 5: nothing else can change it.
    let is_v = |e: &Handle<Expression>| matches!(f.expressions[*e], Expression::LocalVariable(of) if of == v);
    let only_read = f
        .expressions
        .iter()
        .all(|(_, e)| matches!(e, Expression::Load { .. }) || !parts(e).iter().any(is_v));
    if !only_read || writes(f, &f.body, v) != stores {
        return None;
    }
    // 1 and 6: the numbers.
    let ((kind, start), (of_step, step), (of_end, end)) = (start, step, end);
    let (lowest, highest) = if kind == 1 {
        (i32::MIN as i64, i32::MAX as i64)
    } else {
        (0, u32::MAX as i64)
    };
    let turns = whole(start, step, end, up, with_end, lowest, highest)?;
    (kind == of_step && kind == of_end && turns <= MAX_STEPS).then_some(v)
}

struct CountDown<'a> {
    expressions: &'a mut Arena<Expression>,
    /// The budget, and the numbers 0 and 1.
    left: Handle<Expression>,
    none: Handle<Expression>,
    one: Handle<Expression>,
    /// Counters of the loops that go without.
    free: HashSet<Handle<LocalVariable>>,
    counted: usize,
}

impl CountDown<'_> {
    fn block(&mut self, block: &mut Block) {
        for statement in block.iter_mut() {
            match statement {
                Statement::Block(inner) => self.block(inner),
                Statement::If { accept, reject, .. } => {
                    self.block(accept);
                    self.block(reject);
                }
                Statement::Switch { cases, .. } => cases.iter_mut().for_each(|c| self.block(&mut c.body)),
                Statement::Loop { body, continuing, .. } => {
                    self.block(body);
                    self.block(continuing);
                    // No other loop steps the variable of one that goes without.
                    let of = |s: &Statement| match s {
                        Statement::Store { pointer, .. } => Some(self.expressions[*pointer].clone()),
                        _ => None,
                    };
                    if continuing
                        .iter()
                        .filter_map(of)
                        .any(|e| matches!(e, Expression::LocalVariable(v) if self.free.contains(&v)))
                    {
                        continue;
                    }
                    self.counted += 1;
                    let CountDown { left, none, one, .. } = *self;
                    // if (left == 0) { break; } left = min(left, left - 1);
                    let mut add = |e| self.expressions.append(e, Span::UNDEFINED);
                    let now = add(Expression::Load { pointer: left });
                    let spent = add(Expression::Binary {
                        op: BinaryOperator::Equal,
                        left: now,
                        right: none,
                    });
                    let less = add(Expression::Binary {
                        op: BinaryOperator::Subtract,
                        left: now,
                        right: one,
                    });
                    let next = add(Expression::Math {
                        fun: MathFunction::Min,
                        arg: now,
                        arg1: Some(less),
                        arg2: None,
                        arg3: None,
                    });
                    let stop = Statement::If {
                        condition: spent,
                        accept: Block::from_vec(vec![Statement::Break]),
                        reject: Block::new(),
                    };
                    let first = vec![
                        Statement::Emit(Range::new_from_bounds(now, next)),
                        stop,
                        Statement::Store { pointer: left, value: next },
                    ];
                    let mut whole = Block::from_vec(first);
                    whole.append(body);
                    *body = whole;
                }
                _ => {}
            }
        }
    }
}

/// Types as the author writes them, in place of the checker's own words.
fn in_wgsl(mut what: String) -> String {
    for (kind, short, long) in [("Float", "f", "f32"), ("Sint", "i", "i32"), ("Uint", "u", "u32")] {
        let scalar = format!("Scalar {{ kind: {kind}, width: 4 }}");
        for (size, n) in [("Bi", 2), ("Tri", 3), ("Quad", 4)] {
            what = what.replace(&format!("Vector {{ size: {size}, scalar: {scalar} }}"), &format!("vec{n}{short}"));
        }
        what = what.replace(&format!("Scalar({scalar})"), long).replace(&scalar, long);
    }
    what.replace("Scalar(Scalar { kind: Bool, width: 1 })", "bool")
}

/// Bytes of every type of a module. naga counts them in 32 bits, where a
/// large enough array comes out small.
struct Sizes(Vec<u64>);

impl Sizes {
    fn of(module: &Module) -> Sizes {
        let mut sizes = Sizes(Vec::with_capacity(module.types.len()));
        // A type comes after every type it is made of, so each is worked out once.
        for (_, ty) in module.types.iter() {
            let bytes = sizes.inner(&ty.inner, module);
            sizes.0.push(bytes);
        }
        sizes
    }

    fn get(&self, ty: Handle<naga::Type>) -> u64 {
        self.0[ty.index()]
    }

    fn inner(&self, inner: &TypeInner, module: &Module) -> u64 {
        match inner {
            TypeInner::Array { base, size, stride } => {
                let count = if let naga::ArraySize::Constant(n) = size { n.get() as u64 } else { u64::MAX };
                count.saturating_mul(self.get(*base).max(*stride as u64))
            }
            TypeInner::Struct { members, span } => {
                // What the members take at the most, each on a boundary of its own.
                let most = members.iter().map(|m| self.get(m.ty).saturating_add(15) / 16 * 16).fold(0, u64::saturating_add);
                // Under 4 GB naga's own count, with its exact spacing, cannot have wrapped.
                if most <= u32::MAX as u64 {
                    *span as u64
                } else {
                    most
                }
            }
            simple => simple.size(module.to_ctx()) as u64,
        }
    }
}

struct Author<'a> {
    source: &'a str,
    module_text: &'a str,
    m: &'a Manifest,
}

impl Author<'_> {
    fn wrote(&self, span: Span) -> bool {
        span.to_range().is_some_and(|r| r.start < self.source.len())
    }

    /// The error at the first of `spans` inside the author's own text.
    fn at(&self, spans: &[Span], what: &str) -> Error {
        match spans.iter().find(|s| self.wrote(**s)) {
            Some(span) => at_line(self.source, span.location(self.module_text).line_number as usize, what),
            // The parser ran past the author's last line into Tomada's.
            None if spans.iter().any(|s| s.is_defined()) => at_line(
                self.source,
                self.source.lines().count().max(1),
                &format!("the code does not end where the file does; look for a missing }} or ; above ({what})"),
            ),
            None => wrong(what),
        }
    }

    fn unread(&self, e: &naga::front::wgsl::ParseError) -> Error {
        let mut what = e.message().to_string();
        // Only the labels say what was expected or which definition clashes.
        let spans: Vec<Span> = e.labels().map(|(span, _)| span).collect();
        for (_, label) in e.labels().filter(|(span, label)| self.wrote(*span) && !label.is_empty()) {
            let _ = write!(what, " ({label})");
        }
        for input in ["time", "seed"] {
            if what.contains(&format!("identifier: `{input}`")) {
                let _ = write!(what, ". To read it, put \"{input}\" in the manifest's inputs");
            }
        }
        if what.contains("identifier: `params`") {
            what.push_str(". There is a params only when the manifest lists some");
        }
        if what.contains("redefinition") && !spans.iter().all(|s| self.wrote(*s)) {
            what.push_str(". Tomada has a helper or value of that name; choose another");
        }
        self.at(&spans, &what)
    }

    /// Bindings, entry points and overrides are Tomada's to write.
    fn nothing_of_its_own(&self, module: &Module) -> Result<()> {
        for (handle, var) in module.global_variables.iter() {
            let span = module.global_variables.get_span(handle);
            if self.wrote(span) && var.space != AddressSpace::Private {
                return Err(self.at(
                    &[span],
                    "an effect declares no bindings, storage or shared memory; Tomada gives it what the manifest's inputs and params name",
                ));
            }
        }
        if self.m.samples > 1 {
            // What one sample leaves behind in them the next would find there.
            if let Some((handle, _)) = module.global_variables.iter().find(|(h, v)| v.space == AddressSpace::Private && self.wrote(module.global_variables.get_span(*h))) {
                return Err(self.at(&[module.global_variables.get_span(handle)], "with samples an effect has no var<private>, which one sample would find as another left it: hand the value to the functions that need it, or leave samples out"));
            }
        }
        if let Some(entry) = module.entry_points.iter().find(|e| e.name != "tomada_corner") {
            let line = self.source.lines().position(|l| l.contains(&format!("fn {}", entry.name))).map_or(1, |l| l + 1);
            return Err(at_line(
                self.source,
                line,
                "an effect has no entry points of its own; write a plain function that takes uv: vec2f and returns vec4f",
            ));
        }
        if let Some((handle, _)) = module.overrides.iter().next() {
            return Err(self.at(&[module.overrides.get_span(handle)], "an effect has no overrides; use a param or a const"));
        }
        let sizes = Sizes::of(module);
        for (handle, _) in module.types.iter() {
            if sizes.get(handle) > MAX_VARIABLE_BYTES {
                // An array written in place has no name of its own; what is declared with it does.
                let globals = module
                    .global_variables
                    .iter()
                    .filter(|(_, v)| v.ty == handle)
                    .map(|(h, _)| module.global_variables.get_span(h));
                let locals = module.functions.iter().flat_map(|(_, f)| {
                    f.local_variables
                        .iter()
                        .filter(|(_, v)| v.ty == handle)
                        .map(|(h, _)| f.local_variables.get_span(h))
                });
                let spans: Vec<Span> = globals.chain(locals).chain([module.types.get_span(handle)]).collect();
                return Err(self.at(&spans, &format!("a value of this type takes more than {MAX_VARIABLE_BYTES} bytes")));
            }
        }
        self.shallow(module)?;
        self.natural(module)
    }

    /// Nothing lies deeper in itself than what writes it out can follow.
    fn shallow(&self, module: &Module) -> Result<()> {
        for (_, f) in module.functions.iter() {
            // What an expression is made of comes before it; one with a name is written once, by itself.
            let mut deep: Vec<usize> = Vec::with_capacity(f.expressions.len());
            for (handle, e) in f.expressions.iter() {
                let under = parts(e)
                    .into_iter()
                    .map(|h| if f.named_expressions.contains_key(&h) { 0 } else { deep[h.index()] })
                    .max();
                deep.push(under.map_or(0, |d| d + 1));
                if deep[handle.index()] > MAX_NESTED {
                    return Err(self.at(
                        &[f.expressions.get_span(handle)],
                        &format!("this expression goes more than {MAX_NESTED} operations deep; give parts of it names with let"),
                    ));
                }
            }
            if let Some(span) = too_deep(&f.body, 0) {
                return Err(self.at(
                    &[span],
                    &format!("blocks lie in each other more than {MAX_NESTED} deep; an else if counts as one, and a switch does not"),
                ));
            }
        }
        Ok(())
    }

    /// Room made by hand between a struct's members is counted in 32 bits,
    /// and one backend writes it out piece by piece. No effect needs any.
    fn natural(&self, module: &Module) -> Result<()> {
        let mut layouts = naga::proc::Layouter::default();
        let sound = layouts.update(module.to_ctx()).is_ok();
        for (handle, ty) in module.types.iter() {
            let TypeInner::Struct { members, span } = &ty.inner else { continue };
            let (mut end, mut widest) = (0u32, naga::proc::Alignment::ONE);
            let mut own = sound;
            for m in members.iter().filter(|_| sound) {
                // No size wraps here: the largest type was looked at before this.
                let layout = layouts[m.ty];
                let at = layout.alignment.round_up(end);
                own &= m.offset == at;
                widest = widest.max(layout.alignment);
                end = at + layout.size;
            }
            if !own || widest.round_up(end) != *span {
                return Err(self.at(
                    &[module.types.get_span(handle)],
                    "a struct has @size or @align in it; leave them out, an effect has no use for them",
                ));
            }
        }
        Ok(())
    }

    fn function(&self, module: &Module, name: &str) -> Result<()> {
        let takes = "takes uv: vec2f and returns vec4f";
        let Some((handle, f)) = module
            .functions
            .iter()
            .find(|(h, f)| f.name.as_deref() == Some(name) && self.wrote(module.functions.get_span(*h)))
        else {
            return Err(wrong(format!(
                "there is no function {name:?}: write `fn {name}(uv: vec2f) -> vec4f`, which returns the pixel at uv"
            )));
        };
        let vector = |ty: Handle<naga::Type>, n: VectorSize| matches!(module.types[ty].inner, TypeInner::Vector { size, scalar } if size == n && scalar.kind == ScalarKind::Float && scalar.width == 4);
        let fits = f.arguments.len() == 1 && vector(f.arguments[0].ty, VectorSize::Bi) && f.result.as_ref().is_some_and(|r| vector(r.ty, VectorSize::Quad));
        if fits {
            Ok(())
        } else {
            Err(self.at(&[module.functions.get_span(handle)], &format!("{name:?} draws the pass, so it {takes}")))
        }
    }

    /// The most work one pixel can take, from how often each loop can turn
    /// and how large what it moves is.
    fn work(&self, module: &Module, info: &ModuleInfo) -> Result<Cost> {
        let sizes = Sizes::of(module);
        let mut known = HashMap::new();
        // A function comes after every function it calls.
        for (handle, f) in module.functions.iter() {
            let cost = Turns::new(self, module, f, &info[handle], &sizes, &known).cost()?;
            known.insert(handle, cost);
        }
        let draw = module.entry_points.iter().position(|e| e.name == "tomada_draw").expect("Tomada wrote it");
        let mut cost = Turns::new(self, module, &module.entry_points[draw].function, info.get_entry_point(draw), &sizes, &known).cost()?;
        // Private variables are there for every pixel, and start out set.
        for (_, var) in module.global_variables.iter().filter(|(_, v)| v.space == AddressSpace::Private) {
            let bytes = sizes.get(var.ty);
            cost.held = cost.held.saturating_add(bytes);
            cost.work = cost.work.saturating_add(weight(bytes));
        }
        // Often one word away from being cheap: say where, and what to write.
        let too_much = |what: String| {
            match cost.copied {
            Some(span) => self.at(&[span], &format!("{what}. Here an array held by let or const is indexed, which copies all of it each time: copy it into a var first, as in `var table = TABLE;`, and index that")),
            None => wrong(what),
        }
        };
        if cost.held > MAX_HELD_BYTES {
            return Err(too_much(format!(
                "{} holds {} bytes of variables at once, in private variables and the functions that call each other; at most {MAX_HELD_BYTES} are allowed",
                self.m.name, cost.held
            )));
        }
        if cost.work > MAX_WORK {
            return Err(too_much(format!(
                "{} can take {} operations for one pixel; at most {MAX_WORK} are allowed. Take fewer samples, fewer turns of the loops inside loops, or smaller arrays",
                self.m.name, cost.work
            )));
        }
        Ok(cost)
    }
}

/// The expressions one is made of.
fn parts(e: &Expression) -> Vec<Handle<Expression>> {
    match *e {
        Expression::Compose { ref components, .. } => components.clone(),
        Expression::Access { base, index } => vec![base, index],
        Expression::AccessIndex { base, .. } => vec![base],
        Expression::Splat { value, .. } => vec![value],
        Expression::Swizzle { vector, .. } => vec![vector],
        Expression::Load { pointer } => vec![pointer],
        Expression::ImageLoad {
            coordinate,
            array_index,
            sample,
            level,
            ..
        } => [Some(coordinate), array_index, sample, level].into_iter().flatten().collect(),
        Expression::Unary { expr, .. } | Expression::Derivative { expr, .. } | Expression::As { expr, .. } => vec![expr],
        Expression::Binary { left, right, .. } => vec![left, right],
        Expression::Select { condition, accept, reject } => vec![condition, accept, reject],
        Expression::Relational { argument, .. } => vec![argument],
        Expression::Math { arg, arg1, arg2, arg3, .. } => [Some(arg), arg1, arg2, arg3].into_iter().flatten().collect(),
        // Values that are there already, and what no effect can write.
        _ => Vec::new(),
    }
}

/// Where blocks lie deeper than [`MAX_NESTED`] in a block that lies `under` others.
fn too_deep(block: &Block, under: usize) -> Option<Span> {
    block.span_iter().find_map(|(statement, span)| {
        if under > MAX_NESTED {
            return Some(*span);
        }
        match statement {
            Statement::Block(inner) => too_deep(inner, under + 1),
            Statement::If { accept, reject, .. } => too_deep(accept, under + 1).or_else(|| too_deep(reject, under + 1)),
            Statement::Switch { cases, .. } => cases.iter().find_map(|c| too_deep(&c.body, under + 1)),
            Statement::Loop { body, continuing, .. } => too_deep(body, under + 1).or_else(|| too_deep(continuing, under + 1)),
            _ => None,
        }
    })
}

/// What a value of this size costs to make, read, write or hand over: one
/// operation for each 16 bytes, which is one vec4f.
fn weight(bytes: u64) -> u64 {
    bytes.div_ceil(16).max(1)
}

/// What one call of a function takes.
#[derive(Clone, Copy, Default)]
struct Cost {
    work: u64,
    /// Turns of all its loops, those of the functions it calls included.
    turns: u64,
    /// Bytes of variables held at once, those of the functions it calls included.
    held: u64,
    /// Where an array that is in no variable is indexed, here or in what it calls.
    copied: Option<Span>,
}

/// Expressions worked out again on every turn of a loop.
type Anew = HashSet<Handle<Expression>>;

/// A constant a loop counts with.
#[derive(Clone, Copy)]
enum Count {
    I32(i64),
    U32(i64),
    F32(f64),
}

/// How often the loops of one function can turn, and the work they do.
struct Turns<'a> {
    author: &'a Author<'a>,
    module: &'a Module,
    f: &'a Function,
    info: &'a FunctionInfo,
    sizes: &'a Sizes,
    known: &'a HashMap<Handle<Function>, Cost>,
}

impl<'a> Turns<'a> {
    fn new(
        author: &'a Author<'a>,
        module: &'a Module,
        f: &'a Function,
        info: &'a FunctionInfo,
        sizes: &'a Sizes,
        known: &'a HashMap<Handle<Function>, Cost>,
    ) -> Turns<'a> {
        Turns {
            author,
            module,
            f,
            info,
            sizes,
            known,
        }
    }

    fn cost(&self) -> Result<Cost> {
        self.once()?;
        let own: Vec<u64> = self.f.local_variables.iter().map(|(_, v)| self.sizes.get(v.ty)).collect();
        // A value that is indexed gets a variable to be copied into.
        let copied: HashSet<Handle<Expression>> = self.f.expressions.iter().filter_map(|(e, _)| self.copies(e)).collect();
        let array = |e: Handle<Expression>| self.copies(e).is_some_and(|base| self.bytes(base) > 16);
        let here = self.f.expressions.iter().find(|(e, _)| array(*e)).map(|(e, _)| self.f.expressions.get_span(e));
        let held = own.iter().copied().chain(copied.iter().map(|e| self.bytes(*e)));
        Ok(Cost {
            // Every call sets its variables to their first values.
            work: own.iter().copied().map(weight).fold(self.block(&self.f.body)?, u64::saturating_add),
            turns: self.turned(&self.f.body)?,
            held: held.fold(self.calls(&self.f.body), u64::saturating_add),
            copied: here.or_else(|| self.f.body.iter().find_map(|s| self.copied_in(s))),
        })
    }

    /// The value a dynamic index into it makes the card copy whole: one that
    /// is in no variable, such as a `let` or a `const`.
    fn copies(&self, e: Handle<Expression>) -> Option<Handle<Expression>> {
        let Expression::Access { base, .. } = self.f.expressions[e] else {
            return None;
        };
        let pointer = self.info[base].ty.inner_with(&self.module.types).pointer_space().is_some();
        (!pointer).then_some(base)
    }

    /// naga copies a value into a variable for every dynamic index into it,
    /// and with two into one value loses track of the first: what it writes
    /// is no code a card can take, and trying costs the card.
    fn once(&self) -> Result<()> {
        let mut seen = HashSet::new();
        for (e, _) in self.f.expressions.iter() {
            let Some(base) = self.copies(e) else { continue };
            let whole = matches!(
                self.info[base].ty.inner_with(&self.module.types),
                TypeInner::Array { .. } | TypeInner::Matrix { .. }
            );
            if whole && !seen.insert(base) {
                return Err(self.author.at(
                    &[self.f.expressions.get_span(e)],
                    "a value held by let, or passed to the function, is indexed twice with numbers worked out in the code, which cards cannot do: put it in a var first, as in `var table = values;`, and index that",
                ));
            }
        }
        Ok(())
    }

    /// The turns of every loop in a block at the most.
    fn turned(&self, block: &Block) -> Result<u64> {
        let mut sum = 0u64;
        for (i, statement) in block.iter().enumerate() {
            sum = sum.saturating_add(match statement {
                Statement::Block(inner) => self.turned(inner)?,
                Statement::If { accept, reject, .. } => self.turned(accept)?.max(self.turned(reject)?),
                Statement::Switch { cases, .. } => cases
                    .iter()
                    .try_fold(0u64, |sum, c| Ok::<_, Error>(sum.saturating_add(self.turned(&c.body)?)))?,
                // Its last look at the condition is a turn begun. `block` has refused a loop without an end.
                Statement::Loop { body, continuing, .. } => {
                    let inside = self.turned(body)?.saturating_add(self.turned(continuing)?);
                    (self.turns(&block[..i], body, continuing).unwrap_or(0) + 1).saturating_mul(inside.saturating_add(1))
                }
                Statement::Call { function, .. } => self.known.get(function).map_or(0, |c| c.turns),
                _ => 0,
            });
        }
        Ok(sum)
    }

    /// Where a function called from a statement indexes such an array.
    fn copied_in(&self, s: &Statement) -> Option<Span> {
        let of = |b: &Block| b.iter().find_map(|s| self.copied_in(s));
        match s {
            Statement::Call { function, .. } => self.known.get(function)?.copied,
            Statement::Block(inner) => of(inner),
            Statement::If { accept, reject, .. } => of(accept).or_else(|| of(reject)),
            Statement::Switch { cases, .. } => cases.iter().find_map(|c| of(&c.body)),
            Statement::Loop { body, continuing, .. } => of(body).or_else(|| of(continuing)),
            _ => None,
        }
    }

    /// The most bytes any function called from `block` holds.
    fn calls(&self, block: &Block) -> u64 {
        let of = |s: &Statement| match s {
            Statement::Call { function, .. } => self.known.get(function).map_or(0, |c| c.held),
            Statement::Block(inner) => self.calls(inner),
            Statement::If { accept, reject, .. } => self.calls(accept).max(self.calls(reject)),
            Statement::Switch { cases, .. } => cases.iter().map(|c| self.calls(&c.body)).max().unwrap_or(0),
            Statement::Loop { body, continuing, .. } => self.calls(body).max(self.calls(continuing)),
            _ => 0,
        };
        block.iter().map(of).max().unwrap_or(0)
    }

    fn bytes(&self, e: Handle<Expression>) -> u64 {
        match &self.info[e].ty {
            TypeResolution::Handle(ty) => self.sizes.get(*ty),
            TypeResolution::Value(inner) => self.sizes.inner(inner, self.module),
        }
    }

    /// The weight of an expression's value.
    fn size(&self, e: Handle<Expression>) -> u64 {
        weight(self.bytes(e))
    }

    /// The work of making an expression's value.
    fn making(&self, e: Handle<Expression>) -> u64 {
        let more = match self.f.expressions[e] {
            Expression::ImageLoad { .. } => 3,
            _ => self.copies(e).map_or(0, |base| self.size(base)),
        };
        self.size(e).saturating_add(more)
    }

    fn block(&self, block: &Block) -> Result<u64> {
        let mut sum = 0u64;
        for (i, (statement, span)) in block.span_iter().enumerate() {
            sum = sum.saturating_add(match statement {
                Statement::Emit(range) => range
                    .clone()
                    .map(|e| self.making(e))
                    .fold(0, u64::saturating_add),
                Statement::Block(inner) => self.block(inner)?,
                Statement::If { accept, reject, .. } => self.block(accept)?.max(self.block(reject)?).saturating_add(1),
                // A case can fall into the next, so they are added up.
                Statement::Switch { cases, .. } => cases.iter().try_fold(1u64, |sum, case| Ok::<_, Error>(sum.saturating_add(self.block(&case.body)?)))?,
                Statement::Loop { body, continuing, break_if } => {
                    let turns = if break_if.is_none() { self.turns(&block[..i], body, continuing) } else { None };
                    let Some(turns) = turns else {
                        return Err(self.author.at(
                            &[*span],
                            &format!("this loop has no fixed end. Write it as `for (var i = 0; i < 32; i++)`, with constants for the start, the end and the step, at most {MAX_STEPS} turns, and nothing else that changes i. To stop sooner, for example at a param, use `if (…) {{ break; }}` inside"),
                        ));
                    };
                    // The condition is worked out once more than the loop turns.
                    let last = body.iter().map_while(|s| if let Statement::Emit(range) = s { Some(range.clone()) } else { None });
                    let last = last.flatten().map(|e| self.making(e)).fold(1, u64::saturating_add);
                    let turn = self.block(body)?.saturating_add(self.block(continuing)?).saturating_add(1);
                    turn.saturating_mul(turns).saturating_add(last)
                }
                Statement::Call { function, arguments, result } => {
                    let handed = arguments.iter().chain(result).map(|e| self.size(*e)).fold(1, u64::saturating_add);
                    self.known.get(function).map_or(0, |c| c.work).saturating_add(handed)
                }
                Statement::Store { value, .. } | Statement::Return { value: Some(value) } => self.size(*value),
                _ => 1,
            });
        }
        Ok(sum)
    }

    fn constant(&self, e: Handle<Expression>) -> Option<Count> {
        let literal = |l: Literal| match l {
            Literal::I32(v) => Some(Count::I32(v as i64)),
            Literal::U32(v) => Some(Count::U32(v as i64)),
            Literal::F32(v) => Some(Count::F32(v as f64)),
            _ => None,
        };
        match self.f.expressions[e] {
            Expression::Literal(l) => literal(l),
            Expression::Constant(c) => match self.module.global_expressions[self.module.constants[c].init] {
                Expression::Literal(l) => literal(l),
                _ => None,
            },
            _ => None,
        }
    }

    fn variable(&self, pointer: Handle<Expression>) -> Option<Handle<LocalVariable>> {
        match self.f.expressions[pointer] {
            Expression::LocalVariable(v) => Some(v),
            _ => None,
        }
    }

    /// Whether `e` is the variable read afresh: in one of `anew`, which are
    /// worked out again on every turn. Read before the loop it never changes.
    /// What is made of a fresh read is fresh too, so nothing else need be asked.
    fn reads(&self, e: Handle<Expression>, v: Handle<LocalVariable>, anew: &Anew) -> bool {
        anew.contains(&e) && matches!(self.f.expressions[e], Expression::Load { pointer } if self.variable(pointer) == Some(v))
    }

    /// The largest number of turns of a loop shaped as `for` with constants,
    /// and `None` for any other. `before` is what comes before it in its block.
    fn turns(&self, before: &[Statement], body: &Block, continuing: &Block) -> Option<u64> {
        let real = |s: &&Statement| !matches!(s, Statement::Emit(_));
        // What is worked out before the first real statement of a block.
        let anew = |block: &Block| -> Anew {
            let first = block
                .iter()
                .map_while(|s| if let Statement::Emit(range) = s { Some(range.clone()) } else { None });
            first.flatten().collect()
        };
        // The step: one store, i = i ± constant.
        let mut steps = continuing.iter().filter(real);
        let (Statement::Store { pointer, value }, None) = (steps.next()?, steps.next()) else {
            return None;
        };
        let v = self.variable(*pointer)?;
        let stepped = anew(continuing);
        let Expression::Binary { op, left, right } = self.f.expressions[*value] else {
            return None;
        };
        let (step, up) = match op {
            BinaryOperator::Add if self.reads(left, v, &stepped) => (self.constant(right)?, true),
            BinaryOperator::Add if self.reads(right, v, &stepped) => (self.constant(left)?, true),
            BinaryOperator::Subtract if self.reads(left, v, &stepped) => (self.constant(right)?, false),
            _ => return None,
        };
        // The end: the loop begins with `if (condition) {} else { break; }`.
        let Statement::If { condition, accept, reject } = body.iter().find(real)? else {
            return None;
        };
        if !accept.is_empty() || !matches!(reject[..], [Statement::Break]) {
            return None;
        }
        // The start: the store just before the loop, or the variable's own first value.
        let start = match before.iter().rev().find(real) {
            Some(Statement::Store { pointer, value }) if self.variable(*pointer) == Some(v) => Some(self.constant(*value)?),
            _ => None,
        };
        let stores = 1 + start.is_some() as usize;
        let start = match start {
            Some(start) => start,
            None => self.constant(self.f.local_variables[v].init?)?,
        };
        if writes(self.f, &self.f.body, v) != stores {
            return None;
        }
        self.end(*condition, v, start, step, up, &anew(body))
    }

    fn end(&self, condition: Handle<Expression>, v: Handle<LocalVariable>, start: Count, step: Count, up: bool, anew: &Anew) -> Option<u64> {
        use BinaryOperator as B;
        let Expression::Binary { op, left, right } = self.f.expressions[condition] else {
            return None;
        };
        if op == B::LogicalAnd {
            return self.end(left, v, start, step, up, anew).or_else(|| self.end(right, v, start, step, up, anew));
        }
        let (op, end) = if self.reads(left, v, anew) {
            (op, self.constant(right)?)
        } else if self.reads(right, v, anew) {
            let turned = match op {
                B::Less => B::Greater,
                B::LessEqual => B::GreaterEqual,
                B::Greater => B::Less,
                B::GreaterEqual => B::LessEqual,
                _ => return None,
            };
            (turned, self.constant(left)?)
        } else {
            return None;
        };
        let with_end = match (op, up) {
            (B::Less, true) | (B::Greater, false) => false,
            (B::LessEqual, true) | (B::GreaterEqual, false) => true,
            _ => return None,
        };
        let turns = match (start, step, end) {
            (Count::I32(start), Count::I32(step), Count::I32(end)) => whole(start, step, end, up, with_end, i32::MIN as i64, i32::MAX as i64)?,
            (Count::U32(start), Count::U32(step), Count::U32(end)) => whole(start, step, end, up, with_end, 0, u32::MAX as i64)?,
            (Count::F32(start), Count::F32(step), Count::F32(end)) => {
                let largest = start.abs().max(end.abs()).max(step);
                // Smaller steps can be lost to rounding, and the loop with them. The
                // smallest numbers of all are nothing on some cards.
                if !(largest.is_finite() && step >= f32::MIN_POSITIVE as f64 && step * 1_048_576.0 >= largest) {
                    return None;
                }
                let way = if up { end - start } else { start - end };
                // Room for what rounding adds.
                ((way.max(0.0) / step) * 1.125).ceil() as u64 + 1
            }
            _ => return None,
        };
        (turns <= MAX_STEPS).then_some(turns)
    }
}

/// Turns of a loop over whole numbers, unless the number would wrap round
/// before the loop ends.
fn whole(start: i64, step: i64, end: i64, up: bool, with_end: bool, lowest: i64, highest: i64) -> Option<u64> {
    if step <= 0 {
        return None;
    }
    let way = if up { end - start } else { start - end } + with_end as i64;
    let turns = if way <= 0 { 0 } else { (way + step - 1) / step };
    let last = if up { start + turns * step } else { start - turns * step };
    (lowest..=highest).contains(&last).then_some(turns as u64)
}

/// How many places of a function can change a local variable: stores to it or
/// into it, and calls handed a pointer to it.
fn writes(f: &Function, block: &Block, v: Handle<LocalVariable>) -> usize {
    let points = |mut e: Handle<Expression>| loop {
        match f.expressions[e] {
            Expression::LocalVariable(at) => return at == v,
            Expression::Access { base, .. } | Expression::AccessIndex { base, .. } => e = base,
            _ => return false,
        }
    };
    block
        .iter()
        .map(|s| match s {
            Statement::Store { pointer, .. } => points(*pointer) as usize,
            Statement::Call { arguments, .. } => arguments.iter().filter(|a| points(**a)).count(),
            Statement::Block(inner) => writes(f, inner, v),
            Statement::If { accept, reject, .. } => writes(f, accept, v) + writes(f, reject, v),
            Statement::Switch { cases, .. } => cases.iter().map(|c| writes(f, &c.body, v)).sum(),
            Statement::Loop { body, continuing, .. } => writes(f, body, v) + writes(f, continuing, v),
            _ => 0,
        })
        .sum()
}
