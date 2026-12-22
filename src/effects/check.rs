//! What an author's WGSL must be before any card sees it: valid, without
//! bindings of its own, and sure to end. The author's text comes first in
//! the finished code, so a line number in it is a line number in the file.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use wgpu::naga::proc::TypeResolution;
use wgpu::naga::valid::{FunctionInfo, ModuleInfo};
use wgpu::naga::{
    self, AddressSpace, BinaryOperator, Block, Expression, Function, Handle, Literal, LocalVariable, Module, ScalarKind, Span, Statement, TypeInner, VectorSize,
};

use super::file::{at_line, wrong, Input, Manifest, Param};
use super::{MAX_HELD_BYTES, MAX_STEPS, MAX_VARIABLE_BYTES, MAX_WORK};
use crate::contract::{Error, Result};

const PRELUDE: &str = include_str!("prelude.wgsl");

pub struct Checked {
    pub wgsl: String,
    pub work: u64,
}

/// What Tomada adds below the author's text: the bindings, what the inputs
/// declare, the parameters and the helpers.
fn added(m: &Manifest) -> String {
    let mut out = String::from("\n");
    let _ = writeln!(
        out,
        "struct tomada_Given {{ size: vec4f, clock: vec4f, there: vec4f, back: vec4f, at: vec4f, values: array<vec4f, {}> }};",
        m.params.len().max(1)
    );
    out.push_str("@group(0) @binding(0) var<uniform> tomada_given: tomada_Given;\n@group(0) @binding(1) var tomada_picture: texture_2d<f32>;\n");
    out.push_str("var<private> size: vec2f;\n");
    for (input, name) in [(Input::Time, "time"), (Input::Seed, "seed")] {
        if m.takes(input) {
            let _ = writeln!(out, "var<private> {name}: f32;");
        }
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
    out
}

/// The entry points, once the author's function is known to be there:
/// `tomada_draw` for drawing and `tomada_raw`, whose values are as the
/// function returned them, for testing.
fn entries(m: &Manifest) -> String {
    let mut out = String::from("fn tomada_uv(at: vec2f) -> vec2f {\n    let m = tomada_given.back;\n    let p = at - tomada_given.at.xy;\n    return vec2f(m.x * p.x + m.z * p.y, m.y * p.x + m.w * p.y) / size;\n}\nfn tomada_ready() {\n    size = tomada_given.size.xy;\n");
    if m.takes(Input::Time) {
        out.push_str("    time = tomada_given.clock.x;\n");
    }
    if m.takes(Input::Seed) {
        out.push_str("    seed = tomada_given.clock.y;\n");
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
    let _ = write!(
        out,
        "}}\n@fragment\nfn tomada_draw(@builtin(position) at: vec4f) -> @location(0) vec4f {{\n    tomada_ready();\n    let c = {function}(tomada_uv(at.xy));\n    let whole = vec4f(tomada_finite(c.r), tomada_finite(c.g), tomada_finite(c.b), tomada_finite(c.a));\n    return premultiply(clamp(whole, vec4f(0.0), vec4f(1.0)));\n}}\n@fragment\nfn tomada_raw(@builtin(position) at: vec4f) -> @location(0) vec4f {{\n    tomada_ready();\n    return {function}(tomada_uv(at.xy));\n}}\n"
    );
    out
}

/// Check the author's text and finish it. `bounded` false leaves the loops
/// and the work unchecked; only a test asks for that.
pub fn check(source: &str, m: &Manifest, bounded: bool) -> Result<Checked> {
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
    let module = naga::front::wgsl::parse_str(&wgsl).map_err(|e| author.unread(&e))?;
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
    let work = if bounded { author.work(&module, &info)? } else { 0 };
    Ok(Checked { wgsl, work })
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
    fn work(&self, module: &Module, info: &ModuleInfo) -> Result<u64> {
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
        Ok(cost.work)
    }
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
        let own: Vec<u64> = self.f.local_variables.iter().map(|(_, v)| self.sizes.get(v.ty)).collect();
        // A value that is indexed gets a variable to be copied into.
        let copied: HashSet<Handle<Expression>> = self.f.expressions.iter().filter_map(|(e, _)| self.copies(e)).collect();
        let array = |e: Handle<Expression>| self.copies(e).is_some_and(|base| self.bytes(base) > 16);
        let here = self.f.expressions.iter().find(|(e, _)| array(*e)).map(|(e, _)| self.f.expressions.get_span(e));
        let held = own.iter().copied().chain(copied.iter().map(|e| self.bytes(*e)));
        Ok(Cost {
            // Every call sets its variables to their first values.
            work: own.iter().copied().map(weight).fold(self.block(&self.f.body)?, u64::saturating_add),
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
                    self.block(body)?.saturating_add(self.block(continuing)?).saturating_add(1).saturating_mul(turns)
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
                // Smaller steps can be lost to rounding, and the loop with them.
                if !(largest.is_finite() && step > 0.0 && step * 1_048_576.0 >= largest) {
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
