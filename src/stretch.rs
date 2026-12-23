//! `group_range` by a stretch of time: everything that lies wholly in it goes
//! into the group, and whatever does not is told of. It comes to cuts, groups
//! put inside the group and one `group_range` that names each thing, and those
//! are stored: replay looks at no stretch again.

use std::collections::BTreeMap;

use crate::contract::{Clip, Code, Error, Op, Result, State, Stream, Time, Timeline};
use crate::footage;
use crate::groups::{self, within};
use crate::links::{Links, Step};
use crate::state::{self, AssetCheck};

fn invalid(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// Most names of one kind in a note. The rest are counted.
const NAMED: usize = 3;

/// A thing on the timeline, as far as the stretch goes.
struct Thing {
    kind: Kind,
    id: String,
    path: Option<String>,
    link: Option<String>,
    inside: bool,
    /// Some of it is in the stretch.
    touches: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Clip,
    Caption,
    Layer,
}

/// Everything there is, with where it lies to `from .. to`.
fn things(state: &State, from: Time, to: Time) -> Result<Vec<Thing>> {
    let mut out = Vec::new();
    let mut add = |kind, id: &str, path: Option<&str>, link: Option<&String>, start: Time, end: Option<Time>| {
        let inside = start >= from && end.is_some_and(|e| e <= to);
        let touches = start < to && end.is_none_or(|e| e > from);
        out.push(Thing { kind, id: id.to_string(), path: path.map(str::to_string), link: link.cloned(), inside, touches });
    };
    if let Some(tl) = &state.timeline {
        for c in &tl.clips {
            add(Kind::Clip, &c.id, c.group.as_deref(), c.link.as_ref(), c.start, Some(footage::end(c)?));
        }
        for c in tl.captions.iter().flat_map(|c| &c.cues) {
            add(Kind::Caption, &c.id, c.group.as_deref(), None, c.start, Some(c.end));
        }
    }
    for l in &state.layers {
        let (start, end) = groups::times(l)?;
        add(Kind::Layer, l.id(), groups::of(l), None, start, end);
    }
    Ok(out)
}

/// The outermost group round `path` that is not round `group` as well: what
/// goes into `group` as a whole. `None`: it is in no such group.
pub(crate) fn unit(path: Option<&str>, group: &str) -> Option<String> {
    let path = path?;
    let ends = path.match_indices('/').map(|(i, _)| i).chain([path.len()]);
    ends.map(|i| &path[..i]).find(|outer| !within(group, outer)).map(str::to_string)
}

fn names(ids: &[&str]) -> String {
    let shown: Vec<String> = ids.iter().take(NAMED).map(|id| format!("{id:?}")).collect();
    let more = ids.len().saturating_sub(NAMED);
    shown.join(", ") + &if more > 0 { format!(" and {more} more") } else { String::new() }
}

/// `3 clips ("a", "b", "c"), 1 caption ("d")`.
fn listed<'a>(things: impl Iterator<Item = &'a Thing>) -> String {
    let mut of: BTreeMap<Kind, Vec<&str>> = BTreeMap::new();
    things.for_each(|t| of.entry(t.kind).or_default().push(&t.id));
    let word = |k: &Kind| match k {
        Kind::Clip => "clip",
        Kind::Caption => "caption",
        Kind::Layer => "layer",
    };
    let one = |(kind, ids): (&Kind, &Vec<&str>)| format!("{} {}{} ({})", ids.len(), word(kind), if ids.len() == 1 { "" } else { "s" }, names(ids));
    of.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// Cut every clip that lies over an edge of the stretch, unless it is in the
/// group already or in another one: that goes in whole or not at all. What is linked is cut at the same moment.
fn cuts(links: &mut Links, state: &mut State, group: &str, edges: [Time; 2], (rev, nth): (i64, usize), check: &dyn AssetCheck) -> Result<Vec<Step>> {
    let mut out = Vec::new();
    let over = |tl: &Timeline, at: Time| -> Option<Clip> {
        let crosses = |c: &&Clip| c.start < at && footage::end(c).is_ok_and(|e| at < e) && !c.group.as_deref().is_some_and(|g| within(g, group)) && unit(c.group.as_deref(), group).is_none();
        // The picture first, so that its sound is named after it.
        tl.clips.iter().filter(crosses).min_by_key(|c| c.stream != Stream::Video).cloned()
    };
    for at in edges {
        while let Some(c) = state.timeline.as_ref().and_then(|tl| over(tl, at)) {
            let tl = state.timeline.as_ref().expect("it has a clip");
            let new = crate::links::free_id(tl, format!("{}-from-{}", c.id, at.to_string().replace('/', "-")), &[]);
            let op = Op::SplitClip { id: c.id.clone(), at: Some(at), frame: None, new_id: Some(new), source_in: None, alone: false, links: None };
            for step in links.spread(state, &op, rev, nth, check)? {
                // One op of a batch: what holds only at its end is not asked here.
                state::apply_new(state, &step.op, rev, nth, check, &mut crate::locks::Held::default()).map_err(|e| step.refused(e))?;
                out.push(step);
            }
        }
    }
    Ok(out)
}

/// The edits a `group_range` with a stretch comes to, and what to say of them first.
pub(crate) fn spread(links: &mut Links, state: &State, op: &Op, rev: i64, nth: usize, check: &dyn AssetCheck) -> Result<Vec<Step>> {
    let Op::GroupRange { group, start, end, split, clips, cues, layers } = op else { return Err(invalid("not a group_range")) };
    if !(clips.is_empty() && cues.is_empty() && layers.is_empty()) {
        return Err(invalid("give group_range a stretch, start and end, or clips, cues and layers by their ids, not both"));
    }
    let (Some(from), Some(to), Some(group)) = (*start, *end, group.as_deref()) else {
        return Err(invalid("group_range needs a group and start and end, in seconds of the timeline, for all that lies between; or clips, cues and layers by their ids"));
    };
    groups::check_path(Some(group))?;
    if from.is_negative() || to <= from {
        return Err(invalid(format!("end ({to} s) must be after start ({from} s), and neither before the timeline")));
    }
    if state.timeline.is_none() {
        return Err(invalid("this project has no timeline; create a project with frame_rate to have parts of a film"));
    }
    let mut now = state.clone();
    let mut steps = if *split { cuts(links, &mut now, group, [from, to], (rev, nth), check)? } else { Vec::new() };
    let cut = steps.len();

    let all = things(&now, from, to)?;
    let there = |t: &Thing| t.path.as_deref().is_some_and(|p| within(p, group));
    let units: Vec<Option<String>> = all.iter().map(|t| unit(t.path.as_deref(), group)).collect();
    // One that stays keeps back what it is linked with and the group it is in, and those others again.
    let mut comes: Vec<bool> = all.iter().map(|t| there(t) || t.inside).collect();
    loop {
        let stays = |i: usize| !comes[i];
        let kept: Vec<usize> = (0..all.len())
            .filter(|i| comes[*i] && !there(&all[*i]))
            .filter(|i| (0..all.len()).any(|j| stays(j) && (units[*i].is_some() && units[*i] == units[j] || all[*i].link.is_some() && all[*i].link == all[j].link)))
            .collect();
        if kept.is_empty() {
            break;
        }
        kept.into_iter().for_each(|i| comes[i] = false);
    }
    let new = |i: &usize| comes[*i] && !there(&all[*i]);
    let out: Vec<usize> = (0..all.len()).filter(|i| !comes[*i] && all[*i].touches).collect();
    let left: Vec<&Thing> = out.iter().map(|i| &all[*i]).collect();
    let mut others: Vec<&str> = out.iter().filter_map(|i| units[*i].as_deref()).collect();
    let of_others = others.len();
    others.sort();
    others.dedup();
    let others = if others.is_empty() { String::new() } else { format!(", {of_others} of them in group{} {}", if others.len() == 1 { "" } else { "s" }, names(&others)) };
    // Whole for itself, and kept back by another.
    let held = left.iter().filter(|t| t.inside).count();
    let why = if held == 0 { String::new() } else { format!(" ({held} of them because of what they are linked or grouped with)") };
    let clip = out.iter().any(|i| all[*i].kind == Kind::Clip && !all[*i].inside && units[*i].is_none());
    let hint = if clip && !split { ". split true cuts the clips there" } else { "" };
    let missing = (!left.is_empty()).then(|| format!("{} not wholly in {from} .. {to} s{why}{others}", listed(left.iter().copied())));
    if !(0..all.len()).any(|i| new(&i)) {
        let already = all.iter().any(|t| there(t) && t.inside);
        let what = if already { "nothing more lies" } else { "nothing lies" };
        return Err(invalid(format!("{what} wholly in {from} .. {to} s to put in group {group:?}{}", missing.map(|m| format!(": {m}{hint}")).unwrap_or_default() + if already { ". group_range changes nothing" } else { "" })));
    }
    // A group goes in whole, with what is set on it.
    let mut whole: Vec<&String> = (0..all.len()).filter(new).filter_map(|i| units[i].as_ref()).collect();
    whole.sort();
    whole.dedup();
    for unit in &whole {
        let name = unit.rsplit('/').next().unwrap_or(unit);
        steps.push(Step { op: Op::RenameGroup { group: unit.to_string(), to: Some(format!("{group}/{name}")) }, partner: None });
    }
    let ids = |kind: Kind| -> Vec<String> { (0..all.len()).filter(new).filter(|i| units[*i].is_none() && all[*i].kind == kind).map(|i| all[i].id.clone()).collect() };
    let named = Op::GroupRange { group: Some(group.to_string()), start: None, end: None, split: false, clips: ids(Kind::Clip), cues: ids(Kind::Caption), layers: ids(Kind::Layer) };
    if matches!(&named, Op::GroupRange { clips, cues, layers, .. } if !(clips.is_empty() && cues.is_empty() && layers.is_empty())) {
        steps.push(Step { op: named, partner: None });
    }

    if let Some(missing) = missing {
        links.said.push(format!("LEFT OUT of group {group:?}: {missing}{hint}"));
    }
    let inside = listed((0..all.len()).filter(new).map(|i| &all[i]));
    links.said.push(format!("put in group {group:?}: {inside}"));
    if cut > 0 {
        let of: Vec<&str> = steps[..cut].iter().filter_map(|s| if let Op::SplitClip { id, .. } = &s.op { Some(id.as_str()) } else { None }).collect();
        links.said.push(format!("cut at {from} or {to} s: {} clips ({})", of.len(), names(&of)));
    }
    Ok(steps)
}
