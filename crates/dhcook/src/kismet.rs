//! Kismet (UE3 visual scripting) analysis.
//!
//! Dishonored spawns most of its NPCs from level scripts (`DisSeqAct_StartSpawn`) rather
//! than through `m_bSpawnOnBeginPlay`. Some of those actions run as soon as the level is
//! loaded, others only after gameplay events (alarms, objectives, cut-scenes triggered
//! later). We don't run Kismet, so we approximate: a spawner is active at level start when
//! a `StartSpawn` targeting it is reachable from a level-start event through output links,
//! sub-sequence entry points and remote events.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use upk::props::parse_struct_array;
use upk::{Package, Props, Value};

/// (package name, export index) of an actor.
pub type ActorKey = (String, i32);

struct Op {
    class: String,
    /// output index -> [(op, input index)]
    outputs: Vec<Vec<(usize, i32)>>,
    input_names: Vec<String>,
    /// variable link label -> linked variable exports
    vars: Vec<(String, Vec<i32>)>,
    parent: i32,
    pkg: usize,
    idx: i32,
}

/// An object's properties, those it leaves unset taken from its archetypes (a prefab
/// instance's sequence objects keep only what differs from the prefab's own: event names,
/// thresholds, delays).
fn read_props(pkg: &Package, idx: i32) -> Option<Props> {
    let mut props = upk::read_object(pkg, idx).ok()?.props;
    let mut arch = if idx > 0 { pkg.exports[idx as usize - 1].archetype } else { 0 };
    // (a prefab edited over time chains each version's objects to the last's)
    for _ in 0..32 {
        if arch <= 0 || arch as usize > pkg.exports.len() {
            break;
        }
        let Ok(o) = upk::read_object(pkg, arch) else { break };
        for p in o.props.0 {
            if !props.0.iter().any(|q| q.name.eq_ignore_ascii_case(&p.name) && q.index == p.index) {
                props.0.push(p);
            }
        }
        arch = pkg.exports[arch as usize - 1].archetype;
    }
    Some(props)
}

fn struct_array(pkg: &Package, props: &Props, name: &str) -> Vec<Props> {
    match props.array(name) {
        Some((c, off, sz)) => parse_struct_array(pkg, off, sz, c).unwrap_or_default(),
        None => Vec::new(),
    }
}

fn obj_list(pkg: &Package, props: &Props, name: &str) -> Vec<i32> {
    match props.get(name) {
        Some(Value::Array { count, offset, .. }) => {
            let mut r = upk::Reader::at(&pkg.data, *offset);
            (0..*count).filter_map(|_| r.i32().ok()).collect()
        }
        _ => Vec::new(),
    }
}

/// Whether a sequence object belongs to the level (not to a prefab's archetype that came along
/// with it: the prefab's own sequences are templates, the level runs its instances' copies).
fn in_world(pkg: &Package, i: i32) -> bool {
    pkg.obj_path(i).starts_with("TheWorld.")
}

fn is_op_class(c: &str) -> bool {
    // (and the movies' events: `GFxEvent_FSCommand`, a movie's fscommand)
    (c.contains("SeqAct") || c.contains("SeqEvent") || c.contains("SeqEvt") || c.contains("SeqCond") || c == "Sequence" || c == "PrefabSequence" || c == "GFxEvent_FSCommand")
        && !c.contains("SeqVar")
}

/// Spawners whose spawn action runs when the level starts.
pub fn spawners_started_at_load(levels: &[Arc<Package>]) -> HashSet<ActorKey> {
    let mut ops: Vec<Op> = Vec::new();
    let mut by_key: HashMap<(usize, i32), usize> = HashMap::new();
    for (pi, pkg) in levels.iter().enumerate() {
        for i in 1..=pkg.exports.len() as i32 {
            let cls = pkg.class_name(i);
            if !is_op_class(&cls) || !in_world(pkg, i) {
                continue;
            }
            by_key.insert((pi, i), ops.len());
            ops.push(Op { class: cls, outputs: Vec::new(), input_names: Vec::new(), vars: Vec::new(), parent: 0, pkg: pi, idx: i });
        }
    }
    // links
    for k in 0..ops.len() {
        let (pi, idx) = (ops[k].pkg, ops[k].idx);
        let pkg = &levels[pi];
        let Some(props) = read_props(pkg, idx) else { continue };
        let mut outputs = Vec::new();
        for out in struct_array(pkg, &props, "OutputLinks") {
            let mut targets = Vec::new();
            for l in struct_array(pkg, &out, "Links") {
                if let Some(op) = l.object("LinkedOp").filter(|o| *o > 0) {
                    if let Some(&t) = by_key.get(&(pi, op)) {
                        let input = match l.get("InputLinkIdx") {
                            Some(Value::Int(v)) => *v,
                            _ => 0,
                        };
                        targets.push((t, input));
                    }
                }
            }
            outputs.push(targets);
        }
        let inputs = struct_array(pkg, &props, "InputLinks")
            .iter()
            .map(|l| match l.get("LinkDesc") {
                Some(Value::Str(s)) => s.clone(),
                _ => String::new(),
            })
            .collect();
        let vars = struct_array(pkg, &props, "VariableLinks")
            .iter()
            .map(|v| {
                let desc = match v.get("LinkDesc") {
                    Some(Value::Str(s)) => s.clone(),
                    _ => String::new(),
                };
                (desc, obj_list(pkg, v, "LinkedVariables"))
            })
            .collect();
        ops[k].outputs = outputs;
        ops[k].input_names = inputs;
        ops[k].vars = vars;
        ops[k].parent = props.object("ParentSequence").unwrap_or(0);
    }

    // remote events by name, sequence entry events by parent sequence
    let mut remote: HashMap<String, Vec<usize>> = HashMap::new();
    let mut entry: HashMap<(usize, i32), Vec<usize>> = HashMap::new();
    for (k, op) in ops.iter().enumerate() {
        if op.class == "SeqEvent_RemoteEvent" || op.class == "SeqEvent_SequenceActivated" {
            let pkg = &levels[op.pkg];
            if op.class == "SeqEvent_SequenceActivated" {
                entry.entry((op.pkg, op.parent)).or_default().push(k);
            } else if let Some(Value::Name(n)) = read_props(pkg, op.idx).as_ref().and_then(|p| p.get("EventName").cloned()) {
                remote.entry(n.to_ascii_lowercase()).or_default().push(k);
            }
        }
    }

    // flood fill from level-start events
    let mut reached: HashSet<usize> = HashSet::new();
    let mut spawn_inputs: Vec<(usize, i32)> = Vec::new();
    let mut queue: VecDeque<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, o)| o.class == "SeqEvent_LevelLoaded" || o.class == "SeqEvent_LevelBeginning" || o.class == "SeqEvent_LevelStartup")
        .map(|(k, _)| k)
        .collect();
    reached.extend(queue.iter().copied());
    while let Some(k) = queue.pop_front() {
        let op = &ops[k];
        let mut next: Vec<(usize, i32)> = op.outputs.iter().flatten().copied().collect();
        if op.class == "Sequence" || op.class == "PrefabSequence" {
            for &e in entry.get(&(op.pkg, op.idx)).into_iter().flatten() {
                next.push((e, 0));
            }
        }
        if op.class == "SeqAct_ActivateRemoteEvent" {
            if let Some(Value::Name(n)) = read_props(&levels[op.pkg], op.idx).as_ref().and_then(|p| p.get("EventName").cloned()) {
                for &e in remote.get(&n.to_ascii_lowercase()).into_iter().flatten() {
                    next.push((e, 0));
                }
            }
        }
        for (t, input) in next {
            if ops[t].class.contains("StartSpawn") {
                spawn_inputs.push((t, input));
            }
            if reached.insert(t) {
                queue.push_back(t);
            }
        }
    }

    if std::env::var("DH_KISMET_DEBUG").is_ok() {
        // reverse edges: which root events lead to each StartSpawn
        let mut preds: HashMap<usize, Vec<usize>> = HashMap::new();
        for (k, op) in ops.iter().enumerate() {
            for &(t, _) in op.outputs.iter().flatten() {
                preds.entry(t).or_default().push(k);
            }
        }
        for (k, op) in ops.iter().enumerate() {
            if !op.class.contains("StartSpawn") {
                continue;
            }
            let mut seen = HashSet::new();
            let mut q = vec![k];
            let mut roots = std::collections::BTreeMap::new();
            while let Some(x) = q.pop() {
                if !seen.insert(x) {
                    continue;
                }
                let ps = preds.get(&x).cloned().unwrap_or_default();
                if ps.is_empty() {
                    let c = &ops[x].class;
                    let n = if c == "SeqEvent_RemoteEvent" || c == "SeqEvent_SequenceActivated" {
                        format!("{c}:{}", levels[ops[x].pkg].obj_path(ops[x].idx).rsplit('.').next().unwrap_or(""))
                    } else {
                        c.clone()
                    };
                    *roots.entry(n).or_insert(0) += 1;
                }
                q.extend(ps);
            }
            log::info!(
                "kismet: {} reached={} roots={:?}",
                levels[op.pkg].obj_path(op.idx),
                reached.contains(&k),
                roots
            );
        }
    }

    // named variables, for SeqVar_Named lookups
    let mut named: HashMap<(usize, String), Vec<i32>> = HashMap::new();
    for (pi, pkg) in levels.iter().enumerate() {
        for i in 1..=pkg.exports.len() as i32 {
            let c = pkg.class_name(i);
            if c.contains("SeqVar") && !c.contains("Named") && !c.contains("External") {
                if let Some(Value::Name(n)) = read_props(pkg, i).as_ref().and_then(|q| q.get("VarName").cloned()) {
                    if n != "None" {
                        named.entry((pi, n.to_ascii_lowercase())).or_default().push(i);
                    }
                }
            }
        }
    }
    let ctx = VarCtx { levels, ops: &ops, named: &named };

    // resolve the spawners targeted by reached StartSpawn inputs
    let mut out = HashSet::new();
    for (k, input) in spawn_inputs {
        let op = &ops[k];
        let name = op.input_names.get(input.max(0) as usize).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
        if ["stop", "kill", "despawn", "disable", "destroy", "remove"].iter().any(|w| name.contains(w)) {
            continue;
        }
        for (_, vars) in &op.vars {
            for &v in vars {
                for actor in ctx.resolve(op.pkg, v, 0) {
                    out.insert((levels[op.pkg].name.clone(), actor));
                }
            }
        }
    }
    out
}

struct VarCtx<'a> {
    levels: &'a [Arc<Package>],
    ops: &'a [Op],
    named: &'a HashMap<(usize, String), Vec<i32>>,
}

impl VarCtx<'_> {
    /// Actors referenced by a sequence variable (object, object list, named and external vars).
    fn resolve(&self, pi: usize, v: i32, depth: usize) -> Vec<i32> {
        let pkg = &self.levels[pi];
        if v <= 0 || v as usize > pkg.exports.len() || depth > 6 {
            return Vec::new();
        }
        let cls = pkg.class_name(v);
        let Some(p) = read_props(pkg, v) else { return Vec::new() };
        if cls.contains("SeqVar_ObjectList") {
            return obj_list(pkg, &p, "ObjList").into_iter().filter(|o| *o > 0).collect();
        }
        if cls.contains("SeqVar_Named") {
            let Some(Value::Name(want)) = p.get("FindVarName").cloned() else { return Vec::new() };
            let vars = self.named.get(&(pi, want.to_ascii_lowercase())).cloned().unwrap_or_default();
            return vars.into_iter().flat_map(|w| self.resolve(pi, w, depth + 1)).collect();
        }
        if cls.contains("SeqVar_External") {
            // bound to the enclosing Sequence op's variable link with the same label
            let Some(Value::Str(label)) = p.get("VariableLabel").cloned() else { return Vec::new() };
            let seq = p.object("ParentSequence").unwrap_or(0);
            let mut out = Vec::new();
            if let Some(op) = self.ops.iter().find(|o| o.pkg == pi && o.idx == seq) {
                for (desc, vars) in &op.vars {
                    if desc.eq_ignore_ascii_case(&label) {
                        for &w in vars {
                            out.extend(self.resolve(pi, w, depth + 1));
                        }
                    }
                }
            }
            return out;
        }
        p.object("ObjValue").filter(|o| *o > 0).into_iter().collect()
    }
}

// ---------------------------------------------------------------- graph export

use crate::format::{KActor, KInput, KLink, KOp, KOutput, KVal, KVar, Kismet};
use std::collections::BTreeMap;

fn is_var_class(c: &str) -> bool {
    c.contains("SeqVar") || c == "InterpData"
}

/// Editor-only and link properties the runtime has no use for.
const SKIP_PROPS: &[&str] = &[
    "InputLinks",
    "OutputLinks",
    "VariableLinks",
    "EventLinks",
    "ParentSequence",
    "ObjPosX",
    "ObjPosY",
    "ObjComment",
    "ObjColor",
    "DrawWidth",
    "DrawHeight",
    "OutDrawY",
    "InDrawY",
    "VarDrawX",
    "ObjInstanceVersion",
    "SequenceObjects",
    "bSuppressAutoComment",
    "bOutputObjCommentToScreen",
    "DefaultViewX",
    "DefaultViewY",
    "DefaultViewZoom",
    "m_BaseClassVersions",
    "m_FallbackChainCooked",
];

struct Exporter<'a> {
    levels: &'a [Arc<Package>],
    refs: &'a HashMap<ActorKey, KActor>,
    ops: HashMap<(usize, i32), u32>,
    vars: HashMap<(usize, i32), u32>,
    actors: HashMap<(usize, i32), u32>,
    out: Kismet,
}

impl Exporter<'_> {
    fn is_level_actor(&self, pi: usize, o: i32) -> bool {
        let pkg = &self.levels[pi];
        if o <= 0 || o as usize > pkg.exports.len() {
            return false;
        }
        let outer = pkg.exports[o as usize - 1].outer;
        outer > 0 && pkg.obj_path(outer) == "TheWorld.PersistentLevel"
    }

    fn actor(&mut self, pi: usize, o: i32) -> u32 {
        if let Some(&a) = self.actors.get(&(pi, o)) {
            return a;
        }
        let pkg = &self.levels[pi];
        let rec = match self.refs.get(&(pkg.name.clone(), o)) {
            Some(r) => r.clone(),
            None => {
                // not turned into anything: keep its name, class and placement
                let props = read_props(pkg, o);
                let loc = props.as_ref().and_then(|p| p.vector("Location")).unwrap_or([0.0; 3]);
                let rot = props.as_ref().and_then(|p| p.rotator("Rotation")).unwrap_or([0; 3]);
                let path = pkg.obj_path(o);
                KActor {
                    name: path.rsplit('.').next().unwrap_or("").to_string(),
                    class: pkg.class_name(o),
                    position: crate::xform::ue_point(loc),
                    yaw: crate::xform::ue_yaw_to_bevy(rot[1]),
                    // (the UE placement too: matinee tracks relative to it start from there)
                    ue_location: loc,
                    rotation: rot,
                    ..Default::default()
                }
            }
        };
        let a = self.out.actors.len() as u32;
        self.out.actors.push(rec);
        self.actors.insert((pi, o), a);
        a
    }

    fn object(&mut self, pi: usize, o: i32) -> Option<KVal> {
        if o == 0 {
            return None;
        }
        if let Some(&k) = self.ops.get(&(pi, o)) {
            return Some(KVal::Op(k));
        }
        if let Some(&k) = self.vars.get(&(pi, o)) {
            return Some(KVal::Var(k));
        }
        if self.is_level_actor(pi, o) {
            return Some(KVal::Actor(self.actor(pi, o)));
        }
        let pkg = &self.levels[pi];
        if o < 0 && (-o) as usize > pkg.imports.len() || o > 0 && o as usize > pkg.exports.len() {
            return None;
        }
        Some(KVal::Str(pkg.obj_path(o)))
    }

    fn value(&mut self, pi: usize, v: &Value) -> Option<KVal> {
        Some(match v {
            Value::Int(i) => KVal::Int(*i),
            Value::Float(f) => KVal::Float(*f),
            Value::Bool(b) => KVal::Bool(*b),
            Value::Byte(b) => KVal::Int(*b as i32),
            Value::Enum(s) | Value::Name(s) | Value::Str(s) => KVal::Str(s.clone()),
            Value::Object(o) => return self.object(pi, *o),
            Value::Vector(v) => KVal::Vec3(*v),
            Value::Vec2(v) => KVal::List(vec![KVal::Float(v[0]), KVal::Float(v[1])]),
            Value::LinearColor(c) => KVal::List(c.iter().map(|x| KVal::Float(*x)).collect()),
            Value::Color(c) => color(c),
            Value::Rotator(r) => KVal::Vec3([r[0] as f32, r[1] as f32, r[2] as f32]),
            Value::Guid(g) => KVal::Str(format!("{:08x}{:08x}{:08x}{:08x}", g[0], g[1], g[2], g[3])),
            Value::Array { count, offset, size } if *count > 0 && *size == count * 4 => {
                // object references (e.g. ObjList, Targets)
                let pkg = self.levels[pi].clone();
                let mut r = upk::Reader::at(&pkg.data, *offset);
                let items: Vec<i32> = (0..*count).filter_map(|_| r.i32().ok()).collect();
                let valid = |o: i32| o != 0 && (o > 0 && (o as usize) <= pkg.exports.len() || o < 0 && ((-o) as usize) <= pkg.imports.len());
                if !items.iter().all(|&o| valid(o)) {
                    return None;
                }
                KVal::List(items.into_iter().filter_map(|o| self.object(pi, o)).collect())
            }
            _ => return None,
        })
    }

    fn props(&mut self, pi: usize, props: &Props) -> BTreeMap<String, KVal> {
        let mut out = BTreeMap::new();
        for p in &props.0 {
            if SKIP_PROPS.contains(&p.name.as_str()) {
                continue;
            }
            // level names: a map change's secondary levels, a streaming op's levels
            if p.name == "InitiallyLoadedSecondaryLevelNames" {
                if let Value::Array { count, offset, .. } = &p.value {
                    let pkg = self.levels[pi].clone();
                    let mut r = upk::Reader::at(&pkg.data, *offset);
                    let names: Vec<KVal> = (0..*count).map_while(|_| pkg.read_name(&mut r).ok()).map(KVal::Str).collect();
                    out.insert(p.name.clone(), KVal::List(names));
                }
                continue;
            }
            // a console command's commands (strings: "start L_Tower_P")
            if p.name == "Commands" {
                if let Value::Array { count, offset, .. } = &p.value {
                    let pkg = self.levels[pi].clone();
                    let mut r = upk::Reader::at(&pkg.data, *offset);
                    let cmds: Vec<KVal> = (0..*count).map_while(|_| r.fstring().ok()).map(KVal::Str).collect();
                    out.insert(p.name.clone(), KVal::List(cmds));
                }
                continue;
            }
            // `SeqAct_ModifyProperty`'s properties: (name, value) as text
            if p.name == "Properties" && matches!(p.value, Value::Array { .. }) {
                let pkg = self.levels[pi].clone();
                let items: Vec<KVal> = struct_array(&pkg, props, "Properties")
                    .iter()
                    .filter(|s| s.bool("bModifyProperty").unwrap_or(true))
                    .filter_map(|s| Some(KVal::List(vec![KVal::Str(s.name("PropertyName")?.to_string()), KVal::Str(s.name("PropertyValue").unwrap_or_default().to_string())])))
                    .collect();
                if !items.is_empty() {
                    out.insert(p.name.clone(), KVal::List(items));
                }
                continue;
            }
            // enum arrays (stored as names): the brain flags an op sets
            // (`DisSeqAct_AISetBrainFlags`: `EDisAIBrainFlags_*`), the tutorial trackers one
            // switches (`DisSeqAct_ToggleTutorial`: `eTutorialTracker_*`)
            if p.name == "m_FlagsToModify" || p.name == "m_AffectedTutorials" {
                if let Value::Array { count, offset, .. } = &p.value {
                    let pkg = self.levels[pi].clone();
                    let mut r = upk::Reader::at(&pkg.data, *offset);
                    let names: Vec<KVal> = (0..*count).map_while(|_| pkg.read_name(&mut r).ok()).map(KVal::Str).collect();
                    out.insert(p.name.clone(), KVal::List(names));
                }
                continue;
            }
            if p.name == "Levels" {
                let pkg = self.levels[pi].clone();
                let names: Vec<KVal> = struct_array(&pkg, props, "Levels").iter().filter_map(|l| l.name("LevelName").map(|n| KVal::Str(n.to_string()))).collect();
                out.insert(p.name.clone(), KVal::List(names));
                continue;
            }
            if let Some(v) = self.value(pi, &p.value) {
                let key = if p.index > 0 { format!("{}[{}]", p.name, p.index) } else { p.name.clone() };
                out.insert(key, v);
            }
        }
        out
    }
}

/// A colour of a script's (`FadeColor`): red, green, blue and alpha, 0 to 1, as it is shown.
fn color(c: &[u8; 4]) -> KVal {
    KVal::List(c.iter().map(|x| KVal::Float(*x as f32 / 255.0)).collect())
}

/// The levels' ops in the order `cook` lists them: class, name, and the colours they set.
pub fn op_colors_of(levels: &[Arc<Package>]) -> Vec<(String, String, BTreeMap<String, KVal>)> {
    let mut out = Vec::new();
    for pkg in levels {
        for i in (1..=pkg.exports.len() as i32).filter(|&i| in_world(pkg, i)) {
            let cls = pkg.class_name(i);
            if is_op_class(&cls) {
                let props = read_props(pkg, i).unwrap_or_default();
                let colors = props.0.iter().filter(|p| !SKIP_PROPS.contains(&p.name.as_str())).filter_map(|p| if let Value::Color(c) = &p.value { Some((p.name.clone(), color(c))) } else { None }).collect();
                out.push((cls, pkg.obj_name(i).to_string(), colors));
            }
        }
    }
    out
}

/// Export the level scripts of all levels as one graph.
pub fn cook(levels: &[Arc<Package>], refs: &HashMap<ActorKey, KActor>) -> Kismet {
    let mut ex = Exporter { levels, refs, ops: HashMap::new(), vars: HashMap::new(), actors: HashMap::new(), out: Kismet::default() };
    let mut op_list = Vec::new();
    let mut var_list = Vec::new();
    for (pi, pkg) in levels.iter().enumerate() {
        let first = op_list.len() as u32;
        for i in 1..=pkg.exports.len() as i32 {
            let cls = pkg.class_name(i);
            if !in_world(pkg, i) {
                continue;
            }
            if is_op_class(&cls) {
                ex.ops.insert((pi, i), op_list.len() as u32);
                op_list.push((pi, i, cls));
            } else if is_var_class(&cls) {
                ex.vars.insert((pi, i), var_list.len() as u32);
                var_list.push((pi, i, cls));
            }
        }
        ex.out.level_ops.push((first, op_list.len() as u32));
    }
    let str_of = |p: &Props, n: &str| match p.get(n) {
        Some(Value::Str(s)) | Some(Value::Name(s)) => s.clone(),
        _ => String::new(),
    };
    for (pi, i, cls) in op_list {
        let pkg = levels[pi].clone();
        let name = pkg.obj_path(i).rsplit('.').next().unwrap_or("").to_string();
        let Some(props) = read_props(&pkg, i) else {
            ex.out.ops.push(KOp { class: cls, name, ..Default::default() });
            continue;
        };
        let mut op = KOp { class: cls, name, ..Default::default() };
        op.parent = props.object("ParentSequence").and_then(|o| ex.ops.get(&(pi, o)).copied());
        // (a disabled link carries nothing; an input's own delay adds to what reaches it: as
        // roshan's r614/blink research found the original's links work)
        let disabled = |l: &Props| matches!(l.get("bDisabled"), Some(Value::Bool(true)));
        for l in struct_array(&pkg, &props, "InputLinks") {
            let linked = l.object("LinkedOp").and_then(|o| ex.ops.get(&(pi, o)).copied());
            op.inputs.push(KInput { desc: str_of(&l, "LinkDesc"), linked, delay: l.float("ActivateDelay").unwrap_or(0.0).max(0.0), disabled: disabled(&l) });
        }
        for l in struct_array(&pkg, &props, "OutputLinks") {
            let delay = l.float("ActivateDelay").unwrap_or(0.0);
            let mut links = Vec::new();
            for t in struct_array(&pkg, &l, "Links").into_iter().filter(|_| !disabled(&l)) {
                if let Some(&target) = t.object("LinkedOp").and_then(|o| ex.ops.get(&(pi, o))) {
                    let input = match t.get("InputLinkIdx") {
                        Some(Value::Int(v)) => (*v).max(0) as u32,
                        _ => 0,
                    };
                    links.push((target, input, delay));
                }
            }
            let linked = l.object("LinkedOp").and_then(|o| ex.ops.get(&(pi, o)).copied());
            op.outputs.push(KOutput { desc: str_of(&l, "LinkDesc"), links, linked });
        }
        for l in struct_array(&pkg, &props, "VariableLinks") {
            let vars = obj_list(&pkg, &l, "LinkedVariables").into_iter().filter_map(|o| ex.vars.get(&(pi, o)).copied()).collect();
            let write = matches!(l.get("bWriteable"), Some(Value::Bool(true)));
            op.vars.push(KLink { desc: str_of(&l, "LinkDesc"), vars, write });
        }
        op.props = ex.props(pi, &props);
        // events an action attaches to actors (SeqAct_AttachToEvent)
        let events: Vec<KVal> = struct_array(&pkg, &props, "EventLinks")
            .iter()
            .flat_map(|l| obj_list(&pkg, l, "LinkedEvents"))
            .filter_map(|o| ex.ops.get(&(pi, o)).map(|&k| KVal::Op(k)))
            .collect();
        if !events.is_empty() {
            op.props.insert("EventLinks".into(), KVal::List(events));
        }
        // the scripts' post-processing (`ArkUberPpParameters`): the fields it overrides, a
        // group's and the field's own flag both on (the struct's defaults: every group, the
        // depth of field, colour balance but post-desaturation, exposure and gamma)
        if op.class == "DisSeqAct_UberPostProcess" {
            if let Some(Value::Struct(_, pp)) = props.get("m_Parameters") {
                let pp = Props(pp.clone());
                let sub = |p: &Props, n: &str| match p.get(n) {
                    Some(Value::Struct(_, s)) => Props(s.clone()),
                    _ => Props(Vec::new()),
                };
                let flag = |p: &Props, n: &str, d: bool| match p.get(n) {
                    Some(Value::Bool(b)) => *b,
                    _ => d,
                };
                let mut fields: Vec<KVal> = Vec::new();
                let mut put = |name: &str, v: Vec<f32>| {
                    let mut l = vec![KVal::Str(name.into())];
                    l.extend(v.into_iter().map(KVal::Float));
                    fields.push(KVal::List(l));
                };
                let (cb, hdr, dof) = (sub(&pp, "m_CBParameters"), sub(&pp, "m_HDRParameters"), sub(&pp, "m_DOFParameters"));
                if flag(&pp, "m_bOverrideCBParameters", true) {
                    for (f, n, d) in [("shadows", "CrMgYbShadTones", true), ("midtones", "CrMgYbMidTones", true), ("highlights", "CrMgYbHighTones", true)] {
                        if flag(&cb, &format!("m_bOverride{n}"), d) {
                            put(f, cb.vector(&format!("m_{n}")).unwrap_or([0.0; 3]).to_vec());
                        }
                    }
                    for (f, n, d, v) in [("balance_opacity", "Opacity", true, 1.0), ("pre_desaturation", "PreDesaturation", true, 0.0), ("post_desaturation", "PostDesaturation", false, 0.0)] {
                        if flag(&cb, &format!("m_bOverride{n}"), d) {
                            put(f, vec![cb.float(&format!("m_{n}")).unwrap_or(v)]);
                        }
                    }
                }
                if flag(&pp, "m_bOverrideHDRParameters", true) {
                    for (f, n, d, v) in [("exposure", "Exposure", true, 0.0), ("gamma", "GammaAdjustment", true, 1.0), ("film_grain", "FilmGrainNoise", false, 0.0), ("brightness", "GimpBrightness", false, 0.0), ("contrast", "GimpContrast", false, 0.0)] {
                        if flag(&hdr, &format!("m_bOverride{n}"), d) {
                            put(f, vec![hdr.float(&format!("m_{n}")).unwrap_or(v)]);
                        }
                    }
                }
                if flag(&pp, "m_bOverrideDOFParameters", true) {
                    for (f, n, v, scale) in [("focus_distance", "FocusDistance", 1000.0, crate::xform::UNIT), ("in_focus_radius", "InFocusRadius", 300.0, crate::xform::UNIT), ("far_blur", "FarBlurAmount", 0.0, 1.0)] {
                        if flag(&dof, &format!("m_bOverride{n}"), true) {
                            put(f, vec![dof.float(&format!("m_{n}")).unwrap_or(v) * scale]);
                        }
                    }
                }
                op.props.insert("pp_fields".into(), KVal::List(fields));
            }
        }
        // ammunition set, given or taken (type in the original's `eDisAmmoType` order:
        // bullets, explosive bullets, bolts, sleep darts, incendiary bolts, springrazors,
        // grenades, sticky grenades; The Knife of Dunwall's explosive bolts, arc mines,
        // chokedust, stun mines; amount)
        if op.class == "DisSeqAct_ModifyAmmo" {
            const TYPES: [&str; 12] = ["Bullet", "Bullet_Explosive", "Arrow", "Arrow_Sleep", "Arrow_Flare", "SpringRazor", "Grenade", "StickyGrenade", "Arrow_Explosive", "ArcMine", "FlashSmoke", "ArcMineStun"];
            let list: Vec<KVal> = struct_array(&pkg, &props, "m_Ammo")
                .iter()
                .filter_map(|e| {
                    let ty = match e.get("m_AmmoType") {
                        Some(Value::Enum(s)) | Some(Value::Name(s)) => TYPES.iter().position(|t| s.strip_prefix("eDisAmmoType_") == Some(*t))?,
                        _ => 0,
                    };
                    let n = match e.get("m_AmmoAmount") {
                        Some(Value::Int(v)) => *v,
                        _ => 0,
                    };
                    Some(KVal::List(vec![KVal::Int(ty as i32), KVal::Int(n)]))
                })
                .collect();
            op.props.insert("ammo".into(), KVal::List(list));
        }
        // new materials put on characters (slot, material path), resolved by the cooker
        if op.class == "DisSeqAct_NPCSetMaterials" {
            for (key, out) in [("m_NewBodyMaterials", "body_mat_paths"), ("m_NewHeadMaterials", "head_mat_paths")] {
                let list: Vec<KVal> = struct_array(&pkg, &props, key)
                    .iter()
                    .filter_map(|e| {
                        let m = e.object("m_pMaterial").filter(|o| *o != 0)?;
                        let slot = match e.get("m_MaterialIndex") {
                            Some(Value::Int(v)) => *v,
                            _ => 0,
                        };
                        Some(KVal::List(vec![KVal::Int(slot), KVal::Str(pkg.obj_path(m))]))
                    })
                    .collect();
                op.props.insert(out.into(), KVal::List(list));
            }
        }
        // the pad's rumble the op plays (its own `ForceFeedbackWaveform`'s samples: left, right,
        // their shapes, seconds)
        if op.class == "SeqAct_ForceFeedback" {
            if let Some(w) = props.object("FFWaveform").filter(|o| *o > 0) {
                let wave: Vec<KVal> = crate::gamedata::waveform(&pkg, w)
                    .into_iter()
                    .map(|s| KVal::List(vec![KVal::Int(s.left as i32), KVal::Int(s.right as i32), KVal::Int(s.left_fn as i32), KVal::Int(s.right_fn as i32), KVal::Float(s.duration)]))
                    .collect();
                op.props.insert("wave".into(), KVal::List(wave));
            }
        }
        ex.out.ops.push(op);
    }
    let voices = voice_events(levels);
    let texts = blurb_texts(levels);
    for (pi, i, cls) in var_list {
        let pkg = levels[pi].clone();
        let Some(props) = read_props(&pkg, i) else {
            ex.out.vars.push(KVar { class: cls, ..Default::default() });
            continue;
        };
        let mut v = KVar { class: cls.clone(), name: str_of(&props, "VarName"), ..Default::default() };
        if v.name == "None" {
            v.name.clear();
        }
        v.parent = props.object("ParentSequence").and_then(|o| ex.ops.get(&(pi, o)).copied());
        v.props = ex.props(pi, &props);
        // Dishonored keeps matinee data in a separate InterpData object
        if cls == "InterpData" && !v.props.contains_key("InterpLength") {
            if let Some(d) = props.object("m_Data").filter(|o| *o > 0) {
                if let Some(len) = read_props(&pkg, d).and_then(|p| p.float("InterpLength")) {
                    v.props.insert("InterpLength".into(), KVal::Float(len));
                }
            }
        }
        if cls == "InterpData" {
            if let Some(m) = cook_matinee(&pkg, &props, &voices, &texts) {
                if !v.props.contains_key("InterpLength") {
                    v.props.insert("InterpLength".into(), KVal::Float(m.length));
                }
                v.props.insert("Matinee".into(), KVal::Int(ex.out.matinees.len() as i32));
                ex.out.matinees.push(m);
            }
        }
        ex.out.vars.push(v);
    }
    // conversations of the dialogue actors the scripts talk to (The Knife of Dunwall's
    // `DisDLC06DialogOneShot`s too, with Daud as a speaker: roshan's r614/blink research found
    // them missed)
    let dialog_actors: Vec<((usize, i32), u32)> = ex
        .actors
        .iter()
        .filter(|((pi, o), _)| {
            let cls = levels[*pi].class_name(*o);
            cls.contains("DisDialog") || cls.starts_with("DisDLC06Dialog")
        })
        .map(|(k, v)| (*k, *v))
        .collect();
    // every dialogue tree of the levels (by package: the sublevels' own `PersistentLevel`s
    // repeat each other's names, so the Hound Pits' `L_Pub_FromPrison_Script` and
    // `_FromOvrsr_Script_Sleep` both hold a `DisDialogOneShot_1.DisDialogTree_OneShot_0`; once
    // only the first was cooked, and Samuel's welcome on the first morning, which ends the fade
    // in, never ran: the screen stayed black)
    let mut tree_ids: HashMap<(usize, i32), u32> = HashMap::new();
    let mut seen: HashMap<(String, String), u32> = HashMap::new();
    for (pi, pkg) in levels.iter().enumerate() {
        for i in 1..=pkg.exports.len() as i32 {
            if !pkg.class_name(i).starts_with("DisDialogTree") {
                continue;
            }
            let path = pkg.obj_path(i);
            // (a character's tree copied into each package that uses it is the one tree)
            let own = if path.starts_with("TheWorld.") { pkg.name.clone() } else { String::new() };
            if let Some(&t) = seen.get(&(own.clone(), path.clone())) {
                tree_ids.insert((pi, i), t);
                continue;
            }
            if let Some(t) = dialog_tree(pkg, i, &voices) {
                let id = ex.out.dialog_trees.len() as u32;
                seen.insert((own, path), id);
                tree_ids.insert((pi, i), id);
                ex.out.dialog_trees.push(t);
            }
        }
    }
    for ((pi, o), actor) in dialog_actors {
        let pkg = &levels[pi];
        let Some(props) = read_props(pkg, o) else { continue };
        let Some(tree) = props.object("m_pDialogTree").filter(|t| *t > 0) else { continue };
        let Some(&tree) = tree_ids.get(&(pi, tree)) else { continue };
        // (who speaks for a one-shot: the characters its speakers are attached to)
        let attached = |s: &Props| s.object("m_pAttachedActor").filter(|a| *a > 0);
        let me = match props.get("m_MeSpeaker") {
            Some(Value::Struct(_, s)) => attached(&Props(s.clone())),
            _ => None,
        };
        let others: Vec<Option<i32>> = struct_array(pkg, &props, "m_OtherSpeakers").iter().map(attached).collect();
        let me = me.map(|a| ex.actor(pi, a));
        let others = others.into_iter().map(|a| a.map(|a| ex.actor(pi, a))).collect();
        ex.out.dialogs.push(crate::format::KDialog { actor, tree, me, others });
    }
    // objectives (their texts are cooked in English)
    ex.out.objectives = objectives_of(levels);
    // the pickups too, scripted or not: what Corvo uses is named to the scripts listening to
    // everything (`DisSeqEvent_Interact`: the Prison's "Take a weapon")
    // (and the props playing a clip of themselves, to be animated)
    let mut extra: Vec<&ActorKey> = refs.iter().filter(|(_, r)| r.pickup.is_some() || r.ambient.is_some()).map(|(k, _)| k).collect();
    extra.sort();
    for (pkg, o) in extra {
        if let Some(pi) = levels.iter().position(|l| l.name == *pkg) {
            ex.actor(pi, *o);
        }
    }
    ex.out
}

/// Every dialogue tree of the levels as the cook takes them (in its order, each once), with the
/// package each is in: for patching a cooked map's conversations without cooking it again.
pub fn dialog_trees_of(levels: &[Arc<Package>]) -> Vec<(String, crate::format::KDialogTree)> {
    let voices = voice_events(levels);
    let mut out = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for pkg in levels {
        for i in 1..=pkg.exports.len() as i32 {
            if !pkg.class_name(i).starts_with("DisDialogTree") {
                continue;
            }
            let path = pkg.obj_path(i);
            let own = if path.starts_with("TheWorld.") { pkg.name.clone() } else { String::new() };
            if !seen.insert((own, path)) {
                continue;
            }
            if let Some(t) = dialog_tree(pkg, i, &voices) {
                out.push((pkg.name.clone(), t));
            }
        }
    }
    out
}

/// A dialogue tree: its conversations and the graph from its hooks to them.
fn dialog_tree(pkg: &Package, t: i32, voices: &HashMap<[u32; 4], Vec<String>>) -> Option<crate::format::KDialogTree> {
    use crate::format::{KConversation, KDialogNode, KDialogNodeKind, KDialogTree};
    let tp = read_props(pkg, t)?;
    let mut tree = KDialogTree { path: pkg.obj_path(t), ..Default::default() };
    let mut conv_ids: HashMap<i32, u32> = HashMap::new();
    for c in obj_list(pkg, &tp, "m_Conversations").into_iter().filter(|c| *c > 0) {
        let Some(cp) = read_props(pkg, c) else { continue };
        conv_ids.insert(c, tree.conversations.len() as u32);
        tree.conversations.push(conversation(pkg, c, &cp, voices));
    }
    let guid = |p: &Props, k: &str| match p.get(k) {
        Some(Value::Guid(g)) => format!("{:08x}{:08x}{:08x}{:08x}", g[0], g[1], g[2], g[3]),
        _ => String::new(),
    };
    // the graph, from the hooks
    let mut ids: HashMap<i32, i32> = HashMap::new();
    let mut queue: Vec<i32> = Vec::new();
    for h in obj_list(pkg, &tp, "m_DialogHooks").into_iter().filter(|h| *h > 0) {
        if !ids.contains_key(&h) {
            ids.insert(h, queue.len() as i32);
            queue.push(h);
        }
    }
    // (how each node ranks: the highest of the hooks that lead to it, which a line said outside a
    // conversation goes by)
    let mut ranks: Vec<u8> = Vec::new();
    let mut k = 0;
    while k < queue.len() && k < 4000 {
        let n = queue[k];
        k += 1;
        let cls = pkg.class_name(n);
        let p = read_props(pkg, n).unwrap_or_default();
        ranks.push(if cls.starts_with("DisConv_Hook") || cls == "DisConv_DialogHook" { rank_of(&p, 1) } else { 0 });
        let links: Vec<i32> = struct_array(pkg, &p, "m_OutputLinks").iter().map(|l| l.object("m_pLink").unwrap_or(0)).collect();
        // conversations reached through links (characters' trees don't list theirs)
        for &l in &links {
            if l > 0 && !conv_ids.contains_key(&l) && pkg.class_name(l) == "DisConversation" {
                if let Some(cp) = read_props(pkg, l) {
                    conv_ids.insert(l, tree.conversations.len() as u32);
                    tree.conversations.push(conversation(pkg, l, &cp, voices));
                }
            }
        }
        let kind = if let Some(&ci) = conv_ids.get(&n) {
            KDialogNodeKind::Conversation(ci)
        } else {
            match cls.as_str() {
                c if c.starts_with("DisConv_Hook") || c == "DisConv_DialogHook" => {
                    let hook = match p.get("m_HookEnum") {
                        Some(Value::Enum(e)) | Some(Value::Name(e)) => e.clone(),
                        _ => String::new(),
                    };
                    let mut inputs = Vec::new();
                    if let Some(Value::Array { count, offset, .. }) = p.get("m_KismetDialogHooks") {
                        let mut r = upk::Reader::at(&pkg.data, *offset);
                        for _ in 0..*count {
                            match pkg.read_name(&mut r) {
                                Ok(nm) => inputs.push(nm),
                                Err(_) => break,
                            }
                        }
                    }
                    // (the class's own distances: 2, 5 and 10 m; loitering 6 m for 5-7 s)
                    let f = |k: &str, d: f32| p.float(k).unwrap_or(d);
                    let poll = match c {
                        "DisConv_Hook_Distance" => Some(crate::format::KHookPoll::Distance([f("m_fCloseDistance", 200.0), f("m_fMediumDistance", 500.0), f("m_fFarDistance", 1000.0)].map(|x| x * crate::xform::UNIT))),
                        "DisConv_Hook_PlayerLoiter" => Some(crate::format::KHookPoll::Loiter {
                            radius: f("m_fLoiterRadius", 600.0) * crate::xform::UNIT,
                            min: f("m_fLoiterTime_Min", 5.0),
                            max: f("m_fLoiterTime_Max", 7.0),
                        }),
                        // (the class's reach 300 uu, as roshan's r614/blink research read it)
                        "DisConv_Hook_PlayerLookAt" => Some(crate::format::KHookPoll::LookAt {
                            radius: f("m_fLookAtRadius", 300.0) * crate::xform::UNIT,
                            targets: struct_array(pkg, &p, "m_LookAtTargets")
                                .iter()
                                .filter_map(|t| {
                                    let a = t.object("m_pLookAtActor").filter(|o| *o != 0)?;
                                    Some((pkg.obj_name(a).to_string(), t.float("m_fLookAngle").unwrap_or(20.0), t.float("m_fLookAtTime").unwrap_or(2.0)))
                                })
                                .collect(),
                        }),
                        "DisConv_Hook_WitnessedInteraction" => Some(crate::format::KHookPoll::Witness(obj_list(pkg, &p, "m_AssociatedActors").into_iter().map(|o| if o != 0 { pkg.obj_name(o).to_string() } else { String::new() }).collect())),
                        _ => None,
                    };
                    KDialogNodeKind::Hook { hook, inputs, poll }
                }
                // a reference: the conversation it names
                "DisConv_ConversationRef" => match links.first().and_then(|c| conv_ids.get(c)) {
                    Some(&ci) => KDialogNodeKind::Conversation(ci),
                    None => KDialogNodeKind::Pass,
                },
                // lines said outside a conversation (barks, one-liners): a conversation of their own
                "DisConv_Blurb" | "DisConv_NonWord" => {
                    let ci = tree.conversations.len() as u32;
                    let (mut steps, to) = steps_from(pkg, Some(n), voices);
                    steps.extend(to.map(crate::format::KDialogStep::Goto));
                    tree.conversations.push(KConversation { steps, path: pkg.obj_path(n), ..Default::default() });
                    KDialogNodeKind::Conversation(ci)
                }
                "DisConv_CheckStoryFlag" => KDialogNodeKind::StoryFlag(guid(&p, "m_StoryFlag")),
                "DisConv_SetStoryFlag" => KDialogNodeKind::SetStoryFlag(guid(&p, "m_StoryFlag")),
                "DisConv_ConversationFired" | "DisConv_HadConversation" => match p.object("m_pConversation").filter(|c| *c > 0) {
                    Some(c) => KDialogNodeKind::Fired(pkg.obj_path(c)),
                    None => KDialogNodeKind::Pass,
                },
                "DisConv_TimeLimit" => KDialogNodeKind::TimeLimit(p.float("m_fTimeLimitInSeconds").unwrap_or(TIME_LIMIT)),
                "DisConv_CompareDarknessLevel" => KDialogNodeKind::Darkness(p.int("m_LevelToCompare").unwrap_or(0)),
                "DisConv_RandomBranch"
                | "DisConv_RandomSequentialBranch"
                | "DisConv_SequentialBranch"
                | "DisConv_CheckTaskState"
                | "DisConv_IsObjectiveComplete"
                | "DisConv_HasObjective"
                | "DisConv_CheckSpeakerSuspicionLevel"
                | "DisConv_SpeakerInStoryGroup"
                | "DisConv_IsPossessed"
                | "DisConv_SeenDialogLabel"
                | "DisConv_HasInventoryItemEquipped"
                | "DisConv_SpeakerHasTweaks"
                | "DisConv_IsSpeakerAvailable"
                | "DisConv_SpeakerCombatStatus"
                | "DisConv_HasInventoryItem"
                | "DisConv_FactionBranch"
                | "DisConv_SpawnerBranch"
                | "DisConv_CheckSpeakerRelationship" => match branch_of(pkg, &cls, &p) {
                    Some(b) => KDialogNodeKind::Branch(b),
                    None => KDialogNodeKind::Pass,
                },
                "DisConv_KismetActivateRemoteEvent" => match p.get("m_EventName") {
                    Some(Value::Name(e)) | Some(Value::Str(e)) => KDialogNodeKind::Remote(e.clone()),
                    _ => KDialogNodeKind::Pass,
                },
                "DisConv_TryFallbackTree" => KDialogNodeKind::Fallback,
                _ => KDialogNodeKind::Pass,
            }
        };
        // a conversation ends the walk; the rest lead on
        let outs = if matches!(kind, KDialogNodeKind::Conversation(_)) {
            Vec::new()
        } else {
            links
                .iter()
                .map(|&o| {
                    if o <= 0 {
                        return -1;
                    }
                    *ids.entry(o).or_insert_with(|| {
                        queue.push(o);
                        queue.len() as i32 - 1
                    })
                })
                .collect()
        };
        tree.nodes.push(KDialogNode { kind, outs });
    }
    let mut changed = true;
    while changed {
        changed = false;
        for i in 0..tree.nodes.len() {
            for &o in &tree.nodes[i].outs {
                if let Some(to) = usize::try_from(o).ok().filter(|o| *o < ranks.len() && ranks[*o] < ranks[i]) {
                    ranks[to] = ranks[i];
                    changed = true;
                }
            }
        }
    }
    let lines: Vec<i32> = queue.iter().copied().take(tree.nodes.len()).collect();
    for (i, n) in lines.into_iter().enumerate() {
        if let KDialogNodeKind::Conversation(c) = tree.nodes[i].kind {
            if matches!(pkg.class_name(n).as_str(), "DisConv_Blurb" | "DisConv_NonWord") {
                tree.conversations[c as usize].rank = ranks[i].max(1);
            }
        }
    }
    // (and the conversations others go on as that the tree doesn't list)
    let mut k = 0;
    while k < tree.conversations.len() && tree.conversations.len() < 400 {
        let targets: Vec<String> = tree.conversations[k]
            .steps
            .iter()
            .filter_map(|s| if let crate::format::KDialogStep::Goto(p) = s { Some(p.clone()) } else { None })
            .filter(|p| !tree.conversations.iter().any(|c| c.path == *p))
            .collect();
        for path in targets {
            if tree.conversations.iter().any(|c| c.path == path) {
                continue;
            }
            let Some(c) = (1..=pkg.exports.len() as i32).find(|&i| pkg.class_name(i) == "DisConversation" && pkg.obj_path(i) == path) else { continue };
            if let Some(cp) = read_props(pkg, c) {
                tree.conversations.push(conversation(pkg, c, &cp, voices));
            }
        }
        k += 1;
    }
    Some(tree)
}

/// First link of a conversation node's outputs.
fn next_node(pkg: &Package, props: &Props) -> Option<i32> {
    struct_array(pkg, props, "m_OutputLinks").iter().find_map(|l| l.object("m_pLink").filter(|o| *o > 0))
}

/// Walk a conversation from its start along first links, collecting what it does.
/// Voice-over events of dialogue lines (blurb GUID -> Wwise event names), from every
/// `DisDialogVoiceData` (one per speaker voice) of the levels.
pub(crate) fn voice_events(levels: &[Arc<Package>]) -> HashMap<[u32; 4], Vec<String>> {
    let mut out: HashMap<[u32; 4], Vec<String>> = HashMap::new();
    for pkg in levels {
        for i in 1..=pkg.exports.len() as i32 {
            if !pkg.class_name(i).starts_with("DisDialogVoiceData") {
                continue;
            }
            let Some(p) = read_props(pkg, i) else { continue };
            for tree in struct_array(pkg, &p, "m_VoiceData") {
                for b in struct_array(pkg, &tree, "m_Blurbs") {
                    let (Some(Value::Guid(g)), Some(Value::Str(e))) = (b.get("m_GUID"), b.get("m_AkEventName")) else { continue };
                    let list = out.entry(*g).or_default();
                    if !list.contains(e) {
                        list.push(e.clone());
                    }
                }
            }
        }
    }
    out
}

/// An AI voice's barks: every hook of the dialog tree it voices, with the voiced lines
/// reachable from it (through branches and conditions, up to the first blurb). A level's own
/// voice (a spawner's `m_pDialogVoiceData`) keeps every hook, said or not: one its tree has is
/// not asked of the character's everyday voice.
pub fn bark_voice(pkg: &Package, voice: i32, level: bool) -> Option<crate::format::BarkVoice> {
    use crate::format::{BarkHook, BarkVoice};
    let vp = read_props(pkg, voice)?;
    let tree = vp.object("m_pDialogTree").filter(|t| *t > 0)?;
    let mut events: HashMap<[u32; 4], String> = HashMap::new();
    for t in struct_array(pkg, &vp, "m_VoiceData") {
        for b in struct_array(pkg, &t, "m_Blurbs") {
            if let (Some(Value::Guid(g)), Some(Value::Str(e))) = (b.get("m_GUID"), b.get("m_AkEventName")) {
                events.entry(*g).or_insert_with(|| e.clone());
            }
        }
    }
    let tp = read_props(pkg, tree)?;
    let matched = vp.object("m_pMatchedGenericVoice").filter(|o| *o != 0).map(|o| pkg.obj_path(o)).unwrap_or_default();
    let mut out = BarkVoice { name: pkg.obj_path(voice), hooks: Vec::new(), tree: pkg.obj_path(tree), matched, own: Default::default() };
    for h in obj_list(pkg, &tp, "m_DialogHooks") {
        if h <= 0 {
            continue;
        }
        let cls = pkg.class_name(h);
        let Some(hp) = read_props(pkg, h) else { continue };
        // (the hook it answers is its `m_HookEnum`, whatever its class: a `Hook_SuspicionLevel`
        // may be the patrol's chatter, a head turn or a search)
        let class = cls.strip_prefix("DisConv_Hook_").unwrap_or("").to_string();
        let hook = match (cls.as_str(), hp.get("m_HookEnum")) {
            (c, Some(Value::Enum(e))) if c == "DisConv_DialogHook" || c.starts_with("DisConv_Hook_") => e.trim_start_matches("DDH_").to_string(),
            (c, _) if c.starts_with("DisConv_Hook_") => class.to_ascii_uppercase(),
            _ => continue,
        };
        // breadth-first to the blurbs from each output
        let mut lines: Vec<(String, String)> = Vec::new();
        let mut reach: Vec<(f32, bool)> = Vec::new();
        let mut by_output: Vec<Vec<u16>> = Vec::new();
        for link in struct_array(pkg, &hp, "m_OutputLinks").iter().map(|l| l.object("m_pLink").filter(|o| *o > 0)) {
            let mut mine: Vec<u16> = Vec::new();
            let mut seen = HashSet::new();
            let mut queue: VecDeque<(i32, usize)> = link.map(|o| (o, 0)).into_iter().collect();
            while let Some((n, depth)) = queue.pop_front() {
                if !seen.insert(n) || depth > 8 || mine.len() >= 64 {
                    continue;
                }
                let Some(np) = read_props(pkg, n) else { continue };
                match pkg.class_name(n).as_str() {
                    "DisConv_Blurb" | "DisConv_NonWord" => {
                        let text = match np.get("m_Text") {
                            Some(Value::Str(t)) => t.trim().to_string(),
                            _ => String::new(),
                        };
                        if let Some(e) = np.get("m_iBlurbGUID").and_then(|g| if let Value::Guid(g) = g { events.get(g) } else { None }) {
                            let line = (e.clone(), text);
                            let at = lines.iter().position(|l| *l == line).unwrap_or_else(|| {
                                lines.push(line);
                                reach.push(reach_of(&np));
                                lines.len() - 1
                            });
                            if !mine.contains(&(at as u16)) {
                                mine.push(at as u16);
                            }
                        }
                    }
                    "DisConversation" | "DisConv_ConversationRef" => {}
                    // (barks answer Corvo: a branch on who set them off takes its "everyone else"
                    // way, the groups it names being creatures)
                    "DisConv_SpeakerInStoryGroup" if speaker_slot(pkg, &np, np.int("m_iSpeaker").unwrap_or(0)) == 1 => {
                        if let Some(o) = struct_array(pkg, &np, "m_OutputLinks").last().and_then(|l| l.object("m_pLink")).filter(|o| *o > 0) {
                            queue.push_back((o, depth + 1));
                        }
                    }
                    _ => {
                        for l in struct_array(pkg, &np, "m_OutputLinks") {
                            if let Some(o) = l.object("m_pLink").filter(|o| *o > 0) {
                                queue.push_back((o, depth + 1));
                            }
                        }
                    }
                }
            }
            by_output.push(mine);
        }
        // its graph, node by node from its outputs (the lines as above)
        let mut nodes: Vec<crate::format::BarkNode> = Vec::new();
        let mut ids: HashMap<i32, i32> = HashMap::new();
        let mut queue: Vec<i32> = Vec::new();
        let node_of = |o: Option<i32>, ids: &mut HashMap<i32, i32>, queue: &mut Vec<i32>| -> i32 {
            let Some(o) = o.filter(|o| *o > 0) else { return -1 };
            *ids.entry(o).or_insert_with(|| {
                queue.push(o);
                queue.len() as i32 - 1
            })
        };
        let roots: Vec<i32> = struct_array(pkg, &hp, "m_OutputLinks").iter().map(|l| node_of(l.object("m_pLink"), &mut ids, &mut queue)).collect();
        let mut k = 0;
        while k < queue.len() && k < 256 {
            let n = queue[k];
            k += 1;
            let np = read_props(pkg, n).unwrap_or_default();
            let ncls = pkg.class_name(n);
            use crate::format::BarkStep;
            let step = match ncls.as_str() {
                "DisConv_Blurb" | "DisConv_NonWord" => {
                    let text = match np.get("m_Text") {
                        Some(Value::Str(t)) => t.trim().to_string(),
                        _ => String::new(),
                    };
                    match np.get("m_iBlurbGUID").and_then(|g| if let Value::Guid(g) = g { events.get(g) } else { None }) {
                        Some(e) => {
                            let line = (e.clone(), text);
                            let at = lines.iter().position(|l| *l == line).unwrap_or_else(|| {
                                lines.push(line);
                                reach.push(reach_of(&np));
                                lines.len() - 1
                            });
                            BarkStep::Line(at as u16)
                        }
                        None => BarkStep::Pass,
                    }
                }
                "DisConv_CheckSpeakerSuspicionLevel" => BarkStep::Suspicion,
                "DisConv_SpeakerInStoryGroup" => BarkStep::StoryGroup {
                    initiator: speaker_slot(pkg, &np, np.int("m_iSpeaker").unwrap_or(0)) == 1,
                    groups: struct_array(pkg, &np, "m_Branches").iter().map(|b| b.object("m_pStoryGroup").filter(|o| *o != 0).map(|o| pkg.obj_name(o).to_string()).unwrap_or_default()).collect(),
                },
                "DisConv_TimeLimit" => {
                    let secs = np.float("m_fTimeLimitInSeconds").unwrap_or(TIME_LIMIT);
                    if np.bool("m_bApplyGlobally").unwrap_or(true) { BarkStep::TimeLimit(secs) } else { BarkStep::TimeLimitOwn(secs) }
                }
                "DisConv_CheckStoryFlag" => match np.get("m_StoryFlag") {
                    Some(Value::Guid(g)) => BarkStep::Branch(crate::format::KBranch::StoryFlag(format!("{:08x}{:08x}{:08x}{:08x}", g[0], g[1], g[2], g[3]))),
                    _ => BarkStep::Pass,
                },
                "DisConv_KismetActivateRemoteEvent" => match np.get("m_EventName") {
                    Some(Value::Name(e)) | Some(Value::Str(e)) => BarkStep::Output(e.clone()),
                    _ => BarkStep::Pass,
                },
                "DisConversation" => BarkStep::Conversation(pkg.obj_path(n)),
                "DisConv_ConversationRef" => match next_node(pkg, &np).filter(|c| pkg.class_name(*c) == "DisConversation") {
                    Some(c) => BarkStep::Conversation(pkg.obj_path(c)),
                    None => BarkStep::Pass,
                },
                "DisConv_TryFallbackTree" => BarkStep::Fallback,
                "DisConv_ConversationFired" | "DisConv_HadConversation" => match np.object("m_pConversation").filter(|c| *c > 0) {
                    Some(c) => BarkStep::Branch(crate::format::KBranch::Fired(pkg.obj_path(c))),
                    None => BarkStep::Pass,
                },
                "DisConv_CompareDarknessLevel" => BarkStep::Darkness(np.int("m_LevelToCompare").unwrap_or(0)),
                "DisConv_SetStoryFlag" => match np.get("m_StoryFlag") {
                    Some(Value::Guid(g)) => BarkStep::SetFlag(format!("{:08x}{:08x}{:08x}{:08x}", g[0], g[1], g[2], g[3])),
                    _ => BarkStep::Pass,
                },                c => match branch_of(pkg, c, &np) {
                    Some(b) => BarkStep::Branch(b),
                    None => BarkStep::Pass,
                },
            };
            // (a line or a conversation ends the walk)
            let stops = matches!(step, BarkStep::Line(_)) || matches!(ncls.as_str(), "DisConversation" | "DisConv_ConversationRef" | "DisConv_Blurb" | "DisConv_NonWord");
            let outs = if stops { Vec::new() } else { struct_array(pkg, &np, "m_OutputLinks").iter().map(|l| node_of(l.object("m_pLink"), &mut ids, &mut queue)).collect() };
            nodes.push(crate::format::BarkNode { step, outs });
        }
        // (nodes past the cap say nothing)
        let count = nodes.len() as i32;
        for n in nodes.iter_mut() {
            for o in n.outs.iter_mut() {
                if *o >= count {
                    *o = -1;
                }
            }
        }
        use crate::format::BarkStep;
        let speaks = nodes.iter().any(|n| matches!(n.step, BarkStep::Output(_) | BarkStep::Conversation(_)));
        if !lines.is_empty() || speaks || level {
            match out.hooks.iter_mut().find(|x| x.hook == hook) {
                Some(x) => {
                    // (a second node of the same hook: its lines after the first's)
                    let base = x.lines.len() as u16;
                    x.lines.extend(lines);
                    x.reach.extend(reach);
                    for (k, mine) in by_output.into_iter().enumerate() {
                        if x.by_output.len() <= k {
                            x.by_output.push(Vec::new());
                        }
                        x.by_output[k].extend(mine.into_iter().map(|i| i + base));
                    }
                }
                None => {
                    // (a distraction's word picks its output by where the speaker stopped, as
                    // roshan's r614/blink research found 0x00cb0e80 does: the distractor itself,
                    // else its category)
                    let links = if cls == "DisConv_Hook_Distraction" {
                        struct_array(pkg, &hp, "m_DistractionLinks")
                            .iter()
                            .map(|l| (l.object("m_pActor").filter(|o| *o != 0).map(|o| pkg.obj_name(o).to_string()).unwrap_or_default(), l.name("m_DistractionCategory").filter(|c| *c != "None").unwrap_or("").to_string()))
                            .collect()
                    } else if cls == "DisConv_Hook_WitnessedMagic" {
                        // (and a magic witnessed, by the power's component class: `m_MagicTypes`)
                        obj_list(pkg, &hp, "m_MagicTypes").into_iter().map(|o| (if o != 0 { pkg.obj_name(o).to_string() } else { String::new() }, String::new())).collect()
                    } else {
                        Vec::new()
                    };
                    // (the classes' own distances, a suspicion's as roshan's r614/blink research
                    // read it, 0x00cb5b50)
                    let f = |k: &str, d: f32| hp.float(k).unwrap_or(d) * crate::xform::UNIT;
                    let near = match cls.as_str() {
                        "DisConv_Hook_Distance" => Some([f("m_fCloseDistance", 200.0), f("m_fMediumDistance", 500.0), f("m_fFarDistance", 1000.0)]),
                        "DisConv_Hook_SuspicionDist" => Some([f("m_fRadius", 500.0); 3]),
                        _ => None,
                    };
                    out.hooks.push(BarkHook { hook, lines, reach, class, by_output, nodes, roots, links, near })
                }
            }
        }
    }
    (level || !out.hooks.is_empty()).then_some(out)
}

/// The voices' own recordings of the conversations' lines (`BarkVoice::own`): the conversations
/// name each line's first recording (`voice_events`), a shared tree's lines being recorded once
/// for each voice speaking it.
pub fn own_recordings(levels: &[Arc<Package>], trees: &[crate::format::KDialogTree], barks: &mut [crate::format::BarkVoice]) {
    let said: HashSet<&str> = trees.iter().flat_map(|t| &t.conversations).flat_map(|c| &c.steps).filter_map(|s| if let crate::format::KDialogStep::Voice(e) = s { Some(e.as_str()) } else { None }).collect();
    let voices = voice_events(levels);
    for b in barks.iter_mut() {
        b.own.clear();
        let Some((pkg, i)) = levels.iter().find_map(|pkg| (1..=pkg.exports.len() as i32).find(|&i| pkg.class_name(i).starts_with("DisDialogVoiceData") && pkg.obj_path(i) == b.name).map(|i| (pkg, i))) else { continue };
        let Some(vp) = read_props(pkg, i) else { continue };
        for t in struct_array(pkg, &vp, "m_VoiceData") {
            for l in struct_array(pkg, &t, "m_Blurbs") {
                let (Some(Value::Guid(g)), Some(Value::Str(e))) = (l.get("m_GUID"), l.get("m_AkEventName")) else { continue };
                if let Some(first) = voices.get(g).and_then(|v| v.first()).filter(|f| *f != e && !e.is_empty() && said.contains(f.as_str())) {
                    b.own.insert(first.clone(), e.clone());
                }
            }
        }
    }
}

/// The levels' objectives and their tasks, each once (the first package's), in the cook's order:
/// for patching a cooked map's without cooking it again too.
pub fn objectives_of(levels: &[Arc<Package>]) -> Vec<crate::format::KObjective> {
    let mut out: Vec<crate::format::KObjective> = Vec::new();
    for pkg in levels {
        for i in 1..=pkg.exports.len() as i32 {
            if pkg.class_name(i) != "DishonoredObjective" {
                continue;
            }
            let Some(props) = read_props(pkg, i) else { continue };
            let path = pkg.obj_path(i);
            if out.iter().any(|o| o.path == path) {
                continue;
            }
            let mut obj = crate::format::KObjective {
                path,
                text: str_of(&props, "m_Description"),
                tasks: Vec::new(),
                optional: matches!(props.get("m_bOptional"), Some(Value::Bool(true))),
                no_markers: matches!(props.get("m_bShowHUDMarkers"), Some(Value::Bool(false))),
                manual: matches!(props.get("m_bCompleteWhenAllTasksComplete"), Some(Value::Bool(false))),
            };
            for t in obj_list(pkg, &props, "m_Tasks") {
                if t <= 0 {
                    continue;
                }
                let Some(tp) = read_props(pkg, t) else { continue };
                obj.tasks.push(crate::format::KTask {
                    path: pkg.obj_path(t),
                    text: str_of(&tp, "m_Description"),
                    hidden: matches!(tp.get("m_bInitiallyHidden"), Some(Value::Bool(true))),
                    initial: task_initial(&tp),
                });
            }
            out.push(obj);
        }
    }
    out
}

/// A task's starting state when it sets its own (`m_InitialState`, an `EDisTaskState` name); the
/// class's `DTS_Active` is left unset.
fn task_initial(tp: &Props) -> Option<String> {
    match tp.get("m_InitialState") {
        Some(Value::Enum(s)) | Some(Value::Name(s)) if s != "DTS_Active" && !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

fn str_of(p: &Props, n: &str) -> String {
    match p.get(n) {
        Some(Value::Name(s)) | Some(Value::Str(s)) | Some(Value::Enum(s)) => s.clone(),
        _ => String::new(),
    }
}

fn curve(pkg: &Package, p: &Props, name: &str) -> Vec<crate::format::KCurvePoint> {
    let Some(c) = p.struct_props(name) else { return Vec::new() };
    let v3 = |q: &Props, k: &str| match q.get(k) {
        Some(Value::Vector(v)) => *v,
        Some(Value::Float(f)) => [*f, 0.0, 0.0],
        _ => [0.0; 3],
    };
    struct_array(pkg, &c, "Points")
        .iter()
        .map(|q| crate::format::KCurvePoint {
            t: q.float("InVal").unwrap_or(0.0),
            v: v3(q, "OutVal"),
            arrive: v3(q, "ArriveTangent"),
            leave: v3(q, "LeaveTangent"),
            mode: match q.get("InterpMode") {
                Some(Value::Enum(m)) if m == "CIM_Linear" => 0,
                Some(Value::Enum(m)) if m == "CIM_Constant" => 2,
                // the property default (CIM_Linear) isn't serialized
                None => 0,
                _ => 1,
            },
        })
        .collect()
}

/// A matinee's groups and tracks (Dishonored: InterpData.m_Data -> MatineeData.m_RunData).
/// A reusable AI scene (a `MatineeData` "soiree": a distraction's), cooked like a level's.
pub fn cook_soiree(pkg: &Package, idx: i32) -> Option<crate::format::KMatinee> {
    let p = read_props(pkg, idx)?;
    let mut m = cook_matinee(pkg, &p, &HashMap::new(), &HashMap::new())?;
    if let Some(len) = p.struct_props("m_RunData").and_then(|r| r.float("InterpLength")) {
        m.length = len;
    }
    Some(m)
}

/// A package's animation sequences by name (lower case): their set's path, length and soiree
/// markers (kind as `SoireeOffsets` counts them: Accent, Apex, Loop, End, In, Out; time).
type SeqIndex = HashMap<String, Vec<(String, f32, Vec<(usize, f32)>)>>;

fn sequences(pkg: &Package) -> std::sync::Arc<SeqIndex> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<HashMap<String, std::sync::Arc<SeqIndex>>>> = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(i) = cache.lock().unwrap().get(&pkg.name) {
        return i.clone();
    }
    let mut index = SeqIndex::new();
    for i in 1..=pkg.exports.len() as i32 {
        if pkg.class_name(i) != "AnimSequence" {
            continue;
        }
        let Some(p) = read_props(pkg, i) else { continue };
        let name = str_of(&p, "SequenceName");
        let len = p.float("SequenceLength").unwrap_or(0.0);
        if name.is_empty() || len <= 0.0 {
            continue;
        }
        let markers = struct_array(pkg, &p, "Notifies")
            .iter()
            .filter_map(|n| {
                let o = n.object("Notify").filter(|o| *o != 0)?;
                let kind = match pkg.class_name(o).as_str() {
                    "AnimNotify_SoireeAccent" => 0,
                    "AnimNotify_SoireeApex" => 1,
                    "AnimNotify_SoireeLoop" => 2,
                    "AnimNotify_SoireeEnd" => 3,
                    "AnimNotify_SoireeIn" => 4,
                    "AnimNotify_SoireeOut" => 5,
                    _ => return None,
                };
                Some((kind, n.float("Time").unwrap_or(0.0)))
            })
            .collect();
        let set = pkg.obj_path(i).rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or_default();
        index.entry(name.to_ascii_lowercase()).or_default().push((set, len, markers));
    }
    let index = std::sync::Arc::new(index);
    cache.lock().unwrap().insert(pkg.name.clone(), index.clone());
    index
}

/// Every scene of the levels (`InterpData`), as the cook took it before it knew the player's
/// look, the AI's control, materials, colours, sound parameters, slow motion and moves split by
/// axis, and as it takes it now: for giving a cooked map's scenes these. (Their animations'
/// weights, taken since, both have.)
pub fn matinees_of(levels: &[Arc<Package>]) -> Vec<(crate::format::KMatinee, crate::format::KMatinee)> {
    let voices = voice_events(levels);
    let texts = blurb_texts(levels);
    let mut out = Vec::new();
    for pkg in levels {
        for i in (1..=pkg.exports.len() as i32).filter(|&i| pkg.class_name(i) == "InterpData") {
            let Some(p) = read_props(pkg, i) else { continue };
            if let (Some(a), Some(b)) = (cook_matinee_as(pkg, &p, &voices, &texts, true), cook_matinee(pkg, &p, &voices, &texts)) {
                out.push((a, b));
            }
        }
        // (and the distractions' own)
        for i in (1..=pkg.exports.len() as i32).filter(|&i| pkg.class_name(i) == "MatineeData") {
            if let Some(m) = cook_soiree(pkg, i) {
                out.push((m.clone(), m));
            }
        }
    }
    out
}

/// A curve's value and slope at `t` (a float curve; its keys as UE3 plays them).
fn curve_at(points: &[crate::format::KCurvePoint], t: f32) -> (f32, f32) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return (0.0, 0.0) };
    if t <= first.t {
        return (first.v[0], 0.0);
    }
    if t >= last.t {
        return (last.v[0], 0.0);
    }
    let i = points.iter().rposition(|p| p.t <= t).unwrap_or(0);
    let (a, b) = (&points[i], &points[i + 1]);
    let len = (b.t - a.t).max(1e-6);
    let k = (t - a.t) / len;
    match a.mode {
        2 => (a.v[0], 0.0),
        0 => (a.v[0] + (b.v[0] - a.v[0]) * k, (b.v[0] - a.v[0]) / len),
        _ => {
            let (m0, m1) = (a.leave[0] * len, b.arrive[0] * len);
            let (k2, k3) = (k * k, k * k * k);
            let v = (2.0 * k3 - 3.0 * k2 + 1.0) * a.v[0] + (k3 - 2.0 * k2 + k) * m0 + (3.0 * k2 - 2.0 * k3) * b.v[0] + (k3 - k2) * m1;
            let d = (6.0 * k2 - 6.0 * k) * a.v[0] + (3.0 * k2 - 4.0 * k + 1.0) * m0 + (6.0 * k - 6.0 * k2) * b.v[0] + (3.0 * k2 - 2.0 * k) * m1;
            (v, d / len)
        }
    }
}

/// A move split by axis (`InterpTrackMoveAxis`, the move's `SubTracks`): one curve of its three
/// axes' (a key wherever one of them has one).
fn joined(axes: [Vec<crate::format::KCurvePoint>; 3]) -> Vec<crate::format::KCurvePoint> {
    let mut times: Vec<(f32, u8)> = axes.iter().flatten().map(|p| (p.t, p.mode)).collect();
    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    times.dedup_by(|a, b| {
        let same = (a.0 - b.0).abs() < 1e-4;
        if same {
            b.1 = b.1.max(a.1.min(1)).min(if a.1 == 2 || b.1 == 2 { 2 } else { 1 });
        }
        same
    });
    times
        .into_iter()
        .map(|(t, mode)| {
            let at = [0, 1, 2].map(|i| curve_at(&axes[i], t));
            let (v, d) = (at.map(|a| a.0), at.map(|a| a.1));
            crate::format::KCurvePoint { t, v, arrive: d, leave: d, mode }
        })
        .collect()
}

fn cook_matinee(pkg: &Package, idata: &Props, voices: &HashMap<[u32; 4], Vec<String>>, texts: &HashMap<[u32; 4], String>) -> Option<crate::format::KMatinee> {
    cook_matinee_as(pkg, idata, voices, texts, false)
}

/// An animation track's weight, where it has any but all of it throughout.
fn anim_weight(pkg: &Package, tp: &Props) -> Option<crate::format::KTrack> {
    let points = curve(pkg, tp, "FloatTrack");
    points.iter().any(|p| (p.v[0] - 1.0).abs() > 1e-3).then_some(crate::format::KTrack::AnimWeight(points))
}

fn cook_matinee_as(pkg: &Package, idata: &Props, voices: &HashMap<[u32; 4], Vec<String>>, texts: &HashMap<[u32; 4], String>, before: bool) -> Option<crate::format::KMatinee> {
    use crate::format::{KInterpGroup, KMatinee, KTrack};
    let md = idata.object("m_Data").filter(|o| *o > 0).and_then(|d| read_props(pkg, d));
    let groups_of = |p: &Props| -> Vec<i32> {
        match p.struct_props("m_RunData") {
            Some(r) => obj_list(pkg, &r, "InterpGroups"),
            None => obj_list(pkg, p, "InterpGroups"),
        }
    };
    let groups = match &md {
        Some(p) => groups_of(p),
        None => groups_of(idata),
    };
    if groups.is_empty() {
        return None;
    }
    let length = md.as_ref().and_then(|p| p.float("InterpLength")).or(idata.float("InterpLength")).unwrap_or(5.0);
    let mut m = KMatinee { length, ..Default::default() };
    let name_of_obj = |o: i32| -> String {
        let path = pkg.obj_path(o);
        path.rsplit('.').next().unwrap_or(&path).to_string()
    };
    for g in groups.into_iter().filter(|g| *g > 0) {
        let Some(gp) = read_props(pkg, g) else { continue };
        let player = pkg.class_name(g) == "InterpGroupPlayer";
        let anim_sets = upk::props::object_array(pkg, &gp, "GroupAnimSets").into_iter().filter(|o| *o != 0).map(|o| pkg.obj_path(o)).collect();
        let flag = |k: &str| matches!(gp.get(k), Some(Value::Bool(true)));
        let mut group = KInterpGroup {
            name: str_of(&gp, "GroupName"),
            tracks: Vec::new(),
            stage_mark: str_of(&gp, "StageMarkGroup"),
            player,
            anim_sets,
            ai: pkg.class_name(g) == "InterpGroupAI",
            keeps: matches!(gp.get("CanInterruptMatinee"), Some(Value::Bool(false))),
            unhurt: flag("bDisableHitReact"),
            left: if flag("bHideOnInterrupt") {
                1
            } else if flag("bBecomeDynamicOnInterrupt") {
                2
            } else {
                0
            },
        };
        if group.stage_mark.is_empty() || group.stage_mark == "None" {
            group.stage_mark = str_of(&gp, "m_StageMarkGroup");
        }
        if group.stage_mark == "None" {
            group.stage_mark.clear();
        }
        if group.name == "None" {
            group.name.clear();
        }
        // UE3's default name for the player's group
        if player && group.name.is_empty() {
            group.name = "PlayerGroup".into();
        }
        for t in obj_list(pkg, &gp, "InterpTracks").into_iter().filter(|t| *t > 0) {
            let Some(tp) = read_props(pkg, t) else { continue };
            if matches!(tp.get("bDisableTrack"), Some(Value::Bool(true))) {
                continue;
            }
            let keys = |arr: &str| struct_array(pkg, &tp, arr);
            match pkg.class_name(t).as_str() {
                "InterpTrackMove" => {
                    let (mut pos, mut rot) = (curve(pkg, &tp, "PosTrack"), curve(pkg, &tp, "EulerTrack"));
                    // (split by axis: each its own curve)
                    let split: Vec<(String, Vec<crate::format::KCurvePoint>)> = obj_list(pkg, &tp, "SubTracks")
                        .into_iter()
                        .filter(|s| *s > 0 && !before && pkg.class_name(*s) == "InterpTrackMoveAxis")
                        .filter_map(|s| read_props(pkg, s))
                        .map(|p| (str_of(&p, "MoveAxis"), curve(pkg, &p, "FloatTrack")))
                        .collect();
                    if split.iter().any(|(_, c)| !c.is_empty()) {
                        // (the first axis is the enum's default, left unsaid)
                        let axis = |n: &str| split.iter().find(|(a, _)| a.ends_with(n) || (n == "TranslationX" && a.is_empty())).map(|(_, c)| c.clone()).unwrap_or_default();
                        pos = joined([axis("TranslationX"), axis("TranslationY"), axis("TranslationZ")]);
                        rot = joined([axis("RotationX"), axis("RotationY"), axis("RotationZ")]);
                    }
                    group.tracks.push(KTrack::Move { pos, rot, relative: !matches!(tp.get("MoveFrame"), Some(Value::Enum(f)) if f == "IMF_World") });
                }
                "InterpTrackSlomo" if !before => m.slomo = curve(pkg, &tp, "FloatTrack"),
                "DisInterpTrackAllowPlayerLook" if !before => group.tracks.push(KTrack::Look(
                    keys("m_TrackLookAngleKeys")
                        .iter()
                        .map(|k| {
                            let p = k.object("m_pProperties").filter(|o| *o > 0).and_then(|o| read_props(pkg, o)).unwrap_or_default();
                            (k.float("m_fKeyStartTime").unwrap_or(0.0), ["m_fYaw_Min", "m_fYaw_Max", "m_fPitch_Min", "m_fPitch_Max"].map(|n| p.float(n).unwrap_or(0.0)))
                        })
                        .collect(),
                )),
                "InterpTrackAIControl" if !before => group.tracks.push(KTrack::AiControl(
                    keys("m_AIControlKeys")
                        .iter()
                        .map(|k| {
                            let props = k.object("Properties").filter(|o| *o > 0);
                            let p = props.and_then(|o| read_props(pkg, o)).unwrap_or_default();
                            let cls = props.map(|o| pkg.class_name(o)).unwrap_or_default();
                            // (`EAICKBI_Equiped` / `_NotEquiped`, `EAICKBS_Combat` / `_Relaxed`; the
                            // rest leaves it as it is)
                            let held = |n: &str| match str_of(&p, n).as_str() {
                                "EAICKBI_Equiped" => Some(true),
                                "EAICKBI_NotEquiped" => Some(false),
                                _ => None,
                            };
                            let combat = match str_of(&p, "m_DesiredBodyStance").as_str() {
                                "EAICKBS_Combat" => Some(true),
                                "EAICKBS_Relaxed" => Some(false),
                                _ => None,
                            };
                            let target = Some(str_of(&p, "m_TargetName"));
                            let key = crate::format::KAiKey {
                                primary: held("m_DesiredPrimaryItem"),
                                secondary: held("m_DesiredSecondaryItem"),
                                combat,
                                aim: target.clone().filter(|_| cls.contains("NPCAim")),
                                fire: target.filter(|_| cls.contains("NPCFire")),
                            };
                            (k.float("Time").unwrap_or(0.0), key)
                        })
                        .collect(),
                )),
                c @ ("InterpTrackFloatMaterialParam" | "InterpTrackVectorMaterialParam") if !before => {
                    let vector = c == "InterpTrackVectorMaterialParam";
                    let materials: Vec<String> = struct_array(pkg, &tp, "Materials").iter().filter_map(|x| x.object("TargetMaterial").filter(|o| *o != 0).map(|o| pkg.obj_path(o))).collect();
                    let points = curve(pkg, &tp, if vector { "VectorTrack" } else { "FloatTrack" });
                    if !materials.is_empty() && !points.is_empty() {
                        group.tracks.push(KTrack::MatParam { materials, param: str_of(&tp, "ParamName"), points, vector });
                    }
                }
                "InterpTrackColorProp" | "InterpTrackVectorProp" if !before => group.tracks.push(KTrack::Color { prop: str_of(&tp, "PropertyName"), points: curve(pkg, &tp, "VectorTrack") }),
                "InterpTrackAkRTPC" if !before => group.tracks.push(KTrack::Rtpc { name: str_of(&tp, "Param"), points: curve(pkg, &tp, "FloatTrack") }),
                "InterpTrackDirector" => {
                    for k in keys("CutTrack") {
                        m.cuts.push((k.float("Time").unwrap_or(0.0), str_of(&k, "TargetCamGroup")));
                    }
                }
                "InterpTrackFade" => m.fade = curve(pkg, &tp, "FloatTrack"),
                "InterpTrackSoireeControl" => {
                    let ks = keys("SoireeControlKeys");
                    let props: Vec<_> = ks.iter().map(|k| k.object("Properties").filter(|o| *o > 0).and_then(|o| read_props(pkg, o))).collect();
                    group.tracks.push(KTrack::Pins(ks.iter().zip(&props).map(|(k, p)| (k.float("StartTime").unwrap_or(0.0), k.float("KeyLength").unwrap_or(0.0), p.as_ref().map(|p| str_of(p, "m_PinName")).unwrap_or_default())).collect()));
                    group.tracks.push(KTrack::PinModes(
                        props
                            .iter()
                            .map(|p| {
                                let e = |n: &str| p.as_ref().map(|p| str_of(p, n)).unwrap_or_default();
                                let count = p.as_ref().and_then(|p| p.int("m_LoopCount")).unwrap_or(0).max(0) as u32;
                                (e("m_SoireeControlType") == "ESCT_Pause", e("m_BreakMode") == "ESBM_BreakImmediately", count)
                            })
                            .collect(),
                    ));
                }
                "InterpTrackEvent" => {
                    let flag = |n: &str, d: bool| match tp.get(n) {
                        Some(Value::Bool(b)) => *b,
                        _ => d,
                    };
                    let flags = [flag("bFireEventsWhenForwards", true), flag("bFireEventsWhenBackwards", true), flag("bFireEventsWhenJumpingForwards", false)];
                    group.tracks.push(KTrack::EventFlags(keys("EventTrack").iter().map(|k| (k.float("Time").unwrap_or(0.0), str_of(k, "EventName"))).collect(), flags));
                }
                "InterpTrackAkEvent" => group.tracks.push(KTrack::Sound(
                    keys("AkEvents").iter().filter_map(|k| Some((k.float("Time").unwrap_or(0.0), name_of_obj(k.object("Event").filter(|e| *e != 0)?)))).collect(),
                )),
                "InterpTrackVisibility" => group.tracks.push(KTrack::Visibility(
                    keys("VisibilityTrack").iter().map(|k| (k.float("Time").unwrap_or(0.0), !matches!(k.get("Action"), Some(Value::Enum(a)) if a == "EVTA_Hide"))).collect(),
                )),
                "InterpTrackToggle" => {
                    group.tracks.push(KTrack::Toggle(
                        keys("ToggleTrack").iter().map(|k| (k.float("Time").unwrap_or(0.0), !matches!(k.get("ToggleAction"), Some(Value::Enum(a)) if a == "ETTA_Off"))).collect(),
                    ));
                    if matches!(tp.get("TermInstAction"), Some(Value::Enum(a)) if a == "ETTA_Off") {
                        group.tracks.push(KTrack::ToggleEndsOff);
                    }
                }
                "InterpTrackFloatProp" | "InterpTrackFloatMaterialParam" => {
                    let prop = str_of(&tp, "PropertyName");
                    group.tracks.push(KTrack::Float { prop, points: curve(pkg, &tp, "FloatTrack") });
                }
                "InterpTrackStretchAnimControl" => {
                    let ks = keys("AnimSeqs");
                    group.tracks.push(KTrack::Anim(
                        ks.iter()
                            .map(|k| {
                                let name = str_of(k, "AnimSeqName");
                                let looping = name.to_ascii_lowercase().contains("loop");
                                (k.float("StartTime").unwrap_or(0.0), name, k.float("AnimStartOffset").unwrap_or(0.0), k.float("AnimPlayRate").unwrap_or(1.0), looping)
                            })
                            .collect(),
                    ));
                    // each key laid out along its sequence (the group's own sets' first)
                    let index = sequences(pkg);
                    let stretch: Vec<Option<crate::format::KStretch>> = ks
                        .iter()
                        .map(|k| {
                            let found = index.get(&str_of(k, "AnimSeqName").to_ascii_lowercase())?;
                            let (_, len, markers) = found.iter().find(|(set, _, _)| group.anim_sets.iter().any(|s| s.eq_ignore_ascii_case(set))).or(found.first())?;
                            let mut offsets = [0.0f32; 6];
                            for (i, o) in offsets.iter_mut().enumerate() {
                                *o = k.get_idx("SoireeOffsets", i as i32).and_then(|v| if let Value::Float(f) = v { Some(*f) } else { None }).unwrap_or(0.0);
                            }
                            Some(crate::format::KStretch::lay_out(*len, markers, k.float("AnimStartOffset").unwrap_or(0.0), k.float("AnimEndOffset").unwrap_or(0.0), offsets))
                        })
                        .collect();
                    if stretch.iter().any(|s| s.is_some()) {
                        group.tracks.push(KTrack::AnimStretch(stretch));
                    }
                    // (each key's root motion, its properties')
                    let modes: Vec<u8> = ks
                        .iter()
                        .map(|k| match k.object("Properties").filter(|o| *o > 0).and_then(|o| read_props(pkg, o)).as_ref().and_then(|p| p.get("m_MatineeRootMotionMode")) {
                            Some(Value::Enum(e)) if e.ends_with("Translate") => 1,
                            Some(Value::Enum(e)) if e.ends_with("Accel") => 2,
                            _ => 0,
                        })
                        .collect();
                    if modes.iter().any(|m| *m > 0) {
                        group.tracks.push(KTrack::AnimRoot(modes));
                    }
                    group.tracks.extend(anim_weight(pkg, &tp));
                }
                "InterpTrackDialog" => group.tracks.push(KTrack::Dialog(
                    keys("DialogKeys")
                        .iter()
                        .filter_map(|k| {
                            let props = k.object("Properties").filter(|o| *o > 0).and_then(|o| read_props(pkg, o))?;
                            let Some(Value::Guid(g)) = props.get("m_BlurbGUID") else { return None };
                            let event = voices.get(g).and_then(|v| v.first()).cloned().unwrap_or_default();
                            let text = texts.get(g).cloned().unwrap_or_default();
                            (!event.is_empty() || !text.is_empty()).then(|| (k.float("StartTime").unwrap_or(0.0), event, text))
                        })
                        .collect(),
                )),
                // Arkane's scene tracks: keys whose properties name a target (a group of the
                // matinee, or the player)
                "InterpTrackFaceTo" | "InterpTrackLookAt" | "InterpTrackLocomotion" => {
                    let arr = match pkg.class_name(t).as_str() {
                        "InterpTrackFaceTo" => "FaceToKeys",
                        "InterpTrackLookAt" => "LookAtKeys",
                        _ => "LocoKeys",
                    };
                    let mut list = Vec::new();
                    let mut ways = Vec::new();
                    let mut walks = Vec::new();
                    for k in keys(arr) {
                        let Some(kp) = k.object("Properties").filter(|o| *o > 0).and_then(|o| read_props(pkg, o)) else { continue };
                        let target = match kp.get("m_TargetType") {
                            Some(Value::Enum(e)) if e.contains("Player") => "Player".to_string(),
                            _ => str_of(&kp, "m_TargetName"),
                        };
                        ways.push((look_part(kp.get("m_LookAtInfluence")), kp.float("m_SpeedFactor").unwrap_or(0.5)));
                        walks.push((kp.float("m_fTargetStopDistance").unwrap_or(0.0) * crate::xform::UNIT, !matches!(kp.get("WaitForGoalReached"), Some(Value::Bool(false)))));
                        list.push((k.float("StartTime").unwrap_or(0.0), k.float("KeyLength").unwrap_or(1.0), str_of(&kp, "m_SpeedIdxName"), target));
                    }
                    match pkg.class_name(t).as_str() {
                        "InterpTrackFaceTo" => group.tracks.push(KTrack::FaceTo(list.into_iter().map(|(a, b, _, d)| (a, b, d)).collect())),
                        "InterpTrackLookAt" => {
                            group.tracks.push(KTrack::LookAt(list.into_iter().map(|(a, b, _, d)| (a, b, d)).collect()));
                            group.tracks.push(KTrack::LookAtWays(ways));
                        }
                        _ => {
                            group.tracks.push(KTrack::Locomotion(list));
                            group.tracks.push(KTrack::LocoWays(walks));
                        }
                    }
                }
                "InterpTrackFaceFX" => {
                    let list: Vec<_> = keys("FaceFXSeqs").iter().map(|k| (k.float("StartTime").unwrap_or(0.0), str_of(k, "FaceFXSeqName"))).filter(|k| !k.1.is_empty()).collect();
                    if !list.is_empty() {
                        group.tracks.push(KTrack::Face(list));
                    }
                }
                "InterpTrackAttachment" => {
                    let mut list = Vec::new();
                    for k in keys("m_AttachmentKeys") {
                        let Some(kp) = k.object("Properties").filter(|o| *o > 0).and_then(|o| read_props(pkg, o)) else { continue };
                        let detach = matches!(kp.get("m_KeyType"), Some(Value::Enum(e)) if e.contains("Detach"));
                        let info = kp.struct_props("m_AttachmentInfo").unwrap_or_default();
                        let offset = match info.get("RelativeOffset") {
                            Some(Value::Vector(v)) => *v,
                            _ => [0.0; 3],
                        };
                        let rot = match info.get("RelativeRotation") {
                            Some(Value::Rotator(r)) => *r,
                            _ => [0; 3],
                        };
                        list.push((k.float("Time").unwrap_or(0.0), !detach, str_of(&info, "BoneName"), offset, rot));
                    }
                    if !list.is_empty() {
                        group.tracks.push(KTrack::Attach { target: str_of(&tp, "m_TargetName"), keys: list });
                    }
                }
                "InterpTrackAnimControl" => {
                    group.tracks.push(KTrack::Anim(
                        keys("AnimSeqs")
                            .iter()
                            .map(|k| {
                                (
                                    k.float("StartTime").unwrap_or(0.0),
                                    str_of(k, "AnimSeqName"),
                                    k.float("AnimStartOffset").unwrap_or(0.0),
                                    k.float("AnimPlayRate").unwrap_or(1.0),
                                    matches!(k.get("bLooping"), Some(Value::Bool(true))),
                                )
                            })
                            .collect(),
                    ));
                    group.tracks.extend(anim_weight(pkg, &tp));
                }
                _ => {}
            }
        }
        m.groups.push(group);
    }
    m.cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    // the length isn't serialized (Arkane's runtime data): the last key ends it
    if md.as_ref().and_then(|p| p.float("InterpLength")).or(idata.float("InterpLength")).is_none() {
        let mut end: f32 = m.cuts.iter().map(|c| c.0).fold(0.0, f32::max);
        end = m.fade.iter().map(|k| k.t).fold(end, f32::max);
        for g in &m.groups {
            for t in &g.tracks {
                let last = match t {
                    KTrack::Move { pos, rot, .. } => pos.iter().chain(rot.iter()).map(|k| k.t).fold(0.0, f32::max),
                    KTrack::Event(k) | KTrack::EventFlags(k, _) | KTrack::Sound(k) => k.iter().map(|k| k.0).fold(0.0, f32::max),
                    KTrack::Visibility(k) | KTrack::Toggle(k) => k.iter().map(|k| k.0).fold(0.0, f32::max),
                    KTrack::Float { points, .. } => points.iter().map(|k| k.t).fold(0.0, f32::max),
                    KTrack::Anim(k) => k.iter().map(|k| k.0).fold(0.0, f32::max),
                    KTrack::Dialog(k) => k.iter().map(|k| k.0).fold(0.0, f32::max),
                    KTrack::Face(k) => k.iter().map(|k| k.0).fold(0.0, f32::max),
                    KTrack::FaceTo(k) | KTrack::LookAt(k) => k.iter().map(|k| k.0 + k.1).fold(0.0, f32::max),
                    KTrack::Locomotion(k) => k.iter().map(|k| k.0 + k.1).fold(0.0, f32::max),
                    KTrack::Attach { keys, .. } => keys.iter().map(|k| k.0).fold(0.0, f32::max),
                    KTrack::Pins(k) => k.iter().map(|k| k.0 + k.1).fold(0.0, f32::max),
                    KTrack::MatParam { points, vector: false, .. } => points.iter().map(|k| k.t).fold(0.0, f32::max),
                    KTrack::ToggleEndsOff | KTrack::LookAtWays(_) | KTrack::LocoWays(_) | KTrack::AnimStretch(_) | KTrack::AnimWeight(_) | KTrack::AnimRoot(_) | KTrack::PinModes(_) | KTrack::Look(_) | KTrack::AiControl(_) | KTrack::MatParam { .. } | KTrack::Color { .. } | KTrack::Rtpc { .. } => 0.0,
                };
                end = end.max(last);
            }
        }
        m.length = if end > 0.0 { end } else { 5.0 };
    }
    Some(m)
}

/// What a look turns (`ELookAtInfluence`): torso and head 0, the head 1, the eyes 2.
fn look_part(v: Option<&Value>) -> u8 {
    match v {
        Some(Value::Enum(e)) if e == "ELAI_Head" => 1,
        Some(Value::Enum(e)) if e == "ELAI_Eyes" => 2,
        _ => 0,
    }
}

/// Subtitle text of every dialogue blurb, by GUID.
pub(crate) fn blurb_texts(levels: &[Arc<Package>]) -> HashMap<[u32; 4], String> {
    let mut out = HashMap::new();
    for pkg in levels {
        for i in 1..=pkg.exports.len() as i32 {
            let c = pkg.class_name(i);
            if c != "DisConv_Blurb" && c != "DisConv_NonWord" {
                continue;
            }
            let Some(p) = read_props(pkg, i) else { continue };
            if let (Some(Value::Guid(g)), Some(Value::Str(t))) = (p.get("m_iBlurbGUID"), p.get("m_Text")) {
                out.entry(*g).or_insert_with(|| t.trim().to_string());
            }
        }
    }
    out
}

/// A conversation: what it says from its Start (output 0), then its "Interrupted" and "Player
/// Walked Away" ways (outputs 1 and 2), each ended by `End`.
fn conversation(pkg: &Package, conv: i32, cp: &Props, voices: &HashMap<[u32; 4], Vec<String>>) -> crate::format::KConversation {
    use crate::format::KDialogStep;
    let links: Vec<Option<i32>> = struct_array(pkg, cp, "m_OutputLinks").iter().map(|l| l.object("m_pLink").filter(|o| *o > 0)).collect();
    let (mut steps, mut on) = steps_from(pkg, links.first().copied().flatten(), voices);
    let mut tail = |k: usize| {
        let link = links.get(k).copied().flatten()?;
        steps.push(on.take().map_or(KDialogStep::End, KDialogStep::Goto));
        let at = steps.len() as u32;
        let to = walk_steps(pkg, Some(link), voices, &mut steps, &mut HashSet::new());
        steps.push(to.map_or(KDialogStep::End, KDialogStep::Goto));
        Some(at)
    };
    let interrupted = tail(1);
    let walked_away = tail(2);
    if let Some(to) = on {
        steps.push(KDialogStep::Goto(to));
    }
    let flag = |k: &str, d: bool| cp.bool(k).unwrap_or(d);
    crate::format::KConversation {
        label: str_of(cp, "m_Label"),
        steps,
        path: pkg.obj_path(conv),
        once: flag("m_bFireConvOnlyOnce", false),
        interrupted,
        walked_away,
        // (500 uu by the class)
        near: flag("m_bPlayerMustBeNear", false).then(|| cp.float("m_fPlayerNearRadius").unwrap_or(500.0) * crate::xform::UNIT),
        blocking_player: flag("m_bIsBlocking_Player", false),
        blocking: flag("m_bIsBlocking", true),
        stop_for_notice: flag("m_bStopBlockingForAINotice", false),
        stop_for_combat: flag("m_bAlwaysInterruptForCombat", false),
        while_aware: flag("m_bCanStartDuringEnemyAwareness", false),
        not_in_combat: flag("m_bNotWhenPlayerIsInCombat", false),
        partner: partner_tree(pkg, cp),
        barred: barred_speakers(pkg, cp),
        rank: rank_of(cp, 3),
        slots: struct_array(pkg, cp, "m_Speakers")
            .iter()
            .filter_map(|s| s.object("m_pLinkedNode").filter(|o| *o > 0 && pkg.class_name(*o) == "DisConv_OneShotSpeaker"))
            .filter_map(|n| read_props(pkg, n))
            .filter(|p| !p.bool("m_bOptional").unwrap_or(false))
            .filter_map(|p| p.int("m_iOneShotSpeaker").filter(|k| *k >= 0).map(|k| 3 + k))
            .collect(),
        quiets: flag("m_bMakeOtherDialogQuiet", false),
        carries_body: flag("m_bAllowPlayerToCarryBody", false),
    }
}

/// How a conversation or a hook ranks (`m_Priority`; unset, its class's: high, low).
fn rank_of(p: &Props, unset: u8) -> u8 {
    match p.name("m_Priority") {
        Some("NOT_IN_A_CONV") => 0,
        Some("LOW_PRIORITY_CONV") => 1,
        Some("MEDIUM_PRIORITY_CONV") => 2,
        Some("HIGH_PRIORITY_CONV") => 3,
        Some("NOT_INTERRUPTABLE_CONV") => 4,
        _ => unset,
    }
}

/// The speakers a conversation can't start with as they are (their nodes' `m_bNotWhileInCombat`,
/// `m_bNotWhileSuspicious`, `m_bNotWhileFearful`), but for those it can do without (`m_bOptional`).
fn barred_speakers(pkg: &Package, cp: &Props) -> Vec<(i32, u8)> {
    struct_array(pkg, cp, "m_Speakers")
        .iter()
        .filter_map(|s| {
            let n = s.object("m_pLinkedNode").filter(|o| *o > 0)?;
            let p = read_props(pkg, n)?;
            let flag = |k: &str| p.bool(k).unwrap_or(false);
            let when = flag("m_bNotWhileInCombat") as u8 | (flag("m_bNotWhileSuspicious") as u8) << 1 | (flag("m_bNotWhileFearful") as u8) << 2 | (flag("m_bMustHaveLOS") as u8) << 3;
            let slot = match pkg.class_name(n).as_str() {
                "DisConv_MeSpeaker" => 0,
                "DisConv_InitiatorSpeaker" => 1,
                "DisConv_OneShotSpeaker" => 3 + p.int("m_iOneShotSpeaker").filter(|k| *k >= 0)?,
                _ => return None,
            };
            (when != 0 && !flag("m_bOptional")).then_some((slot, when))
        })
        .collect()
}

/// How long a time limit is where the data leaves it (s: `Default__DisConv_TimeLimit`).
const TIME_LIMIT: f32 = 30.0;

/// Who a node's speaker index is (`DisConversation.m_Speakers` of the conversation holding it):
/// 0 the tree's own speaker, 1 the one who set it off, 2 the player, from 3 on a one-shot
/// dialogue's `m_OtherSpeakers` in turn (`DisConv_OneShotSpeaker.m_iOneShotSpeaker`; unset, or
/// past them, the player). A node outside a conversation goes by the class's first three.
fn speaker_slot(pkg: &Package, node: &Props, i: i32) -> i32 {
    let Some(cp) = node.object("m_pOwner").filter(|o| *o > 0 && pkg.class_name(*o) == "DisConversation").and_then(|o| read_props(pkg, o)) else { return i };
    let speakers = struct_array(pkg, &cp, "m_Speakers");
    let Some(s) = usize::try_from(i).ok().and_then(|i| speakers.get(i)) else { return i };
    match s.get("m_Type") {
        Some(Value::Enum(e)) if e == "ME_SPEAKER" => 0,
        Some(Value::Enum(e)) if e == "INITIATOR_SPEAKER" => 1,
        Some(Value::Enum(e)) if e == "PLAYER_SPEAKER" => 2,
        _ => match s.object("m_pLinkedNode").filter(|o| *o > 0) {
            Some(n) => match pkg.class_name(n).as_str() {
                "DisConv_MeSpeaker" => 0,
                "DisConv_InitiatorSpeaker" => 1,
                "DisConv_OneShotSpeaker" => match read_props(pkg, n).and_then(|p| p.int("m_iOneShotSpeaker")).unwrap_or(-1) {
                    k if k >= 0 => 3 + k,
                    _ => 2,
                },
                _ => i,
            },
            None => i,
        },
    }
}

/// The tree the one who sets a conversation off must speak to take part (its
/// `DisConv_InitiatorSpeaker.m_pInitiatorDialogTree`); none for one had without them.
fn partner_tree(pkg: &Package, cp: &Props) -> Option<String> {
    struct_array(pkg, cp, "m_Speakers")
        .iter()
        .filter_map(|s| s.object("m_pLinkedNode").filter(|o| *o > 0 && pkg.class_name(*o) == "DisConv_InitiatorSpeaker"))
        .find_map(|n| read_props(pkg, n)?.object("m_pInitiatorDialogTree").filter(|o| *o != 0).map(|o| pkg.obj_path(o)))
}

/// What a random or in-turn branch goes by: `m_Branches` holds the random one's weights
/// (50/50 by the class) and counts the others' outputs; a shuffled turn's extra output is
/// "Depleted". Turns are each user's own unless applied globally (a shuffled turn's are, by
/// the class).
fn branch_of(pkg: &Package, cls: &str, p: &Props) -> Option<crate::format::KBranch> {
    use crate::format::KBranch;
    let weights: Vec<f32> = match p.get("m_Branches") {
        Some(Value::Array { count, offset, .. }) => {
            let mut r = upk::Reader::at(&pkg.data, *offset);
            (0..*count).filter_map(|_| r.f32().ok()).collect()
        }
        _ => Vec::new(),
    };
    let links = struct_array(pkg, p, "m_OutputLinks").len();
    let flag = |k: &str, d: bool| p.bool(k).unwrap_or(d);
    let slot = |k: &str| speaker_slot(pkg, p, p.int(k).unwrap_or(0));
    Some(match cls {
        "DisConv_RandomBranch" => KBranch::Random { weights: if weights.is_empty() { vec![50.0, 50.0] } else { weights }, unique: flag("m_bTryKeepUnique", true) },
        "DisConv_SequentialBranch" => KBranch::Sequential {
            count: if weights.is_empty() { links } else { weights.len() } as u32,
            looping: flag("m_bLooping", false),
            global: flag("m_bApplyGlobally", false),
        },
        "DisConv_RandomSequentialBranch" => KBranch::Shuffled {
            count: if weights.is_empty() { links.saturating_sub(1) } else { weights.len() } as u32,
            looping: flag("m_bLooping", false),
            global: flag("m_bApplyGlobally", true),
        },
        // (the speaker: slot 1 is the one who set it off)
        "DisConv_CheckSpeakerSuspicionLevel" => KBranch::Suspicion,
        "DisConv_SpeakerInStoryGroup" => KBranch::StoryGroup {
            initiator: slot("m_iSpeaker") == 1,
            groups: struct_array(pkg, p, "m_Branches").iter().map(|b| b.object("m_pStoryGroup").filter(|o| *o != 0).map(|o| pkg.obj_name(o).to_string()).unwrap_or_default()).collect(),
        },
        "DisConv_IsPossessed" => KBranch::Possessed { initiator: slot("m_iSpeaker") == 1 },
        // (tasks and objectives by object path, as the objectives are cooked)
        "DisConv_CheckTaskState" => KBranch::TaskState(pkg.obj_path(p.object("m_pTask").filter(|o| *o != 0)?)),
        "DisConv_IsObjectiveComplete" => KBranch::ObjectiveDone(pkg.obj_path(p.object("m_pObjective").filter(|o| *o != 0)?)),
        "DisConv_HasObjective" => KBranch::HasObjective(pkg.obj_path(p.object("m_pObjective").filter(|o| *o != 0)?)),
        // (the speaker slots: 0 the tree's own, 1 the one who set it off, 2 the player)
        // (none to check: not seen, as the original's)
        "DisConv_SeenDialogLabel" => KBranch::Seen {
            player: matches!(slot("m_iSpeaker"), 1 | 2),
            conv: p.object("m_pConversation").filter(|o| *o > 0).map(|o| pkg.obj_path(o)).unwrap_or_default(),
            label: p.name("m_LabelToCheck").filter(|n| *n != "None").map(|n| n.to_string()).unwrap_or_default(),
        },
        "DisConv_HasInventoryItemEquipped" => KBranch::Equipped(p.object("m_pItemClass").filter(|o| *o != 0).map(|o| pkg.obj_name(o).to_string()).unwrap_or_default()),
        "DisConv_SpeakerHasTweaks" => KBranch::Tweaks {
            initiator: matches!(slot("m_iSpeaker"), 1 | 2),
            tweaks: struct_array(pkg, p, "m_Branches")
                .iter()
                .map(|b| (b.object("m_pTweaks").filter(|o| *o != 0).map(|o| pkg.obj_name(o).to_string()).unwrap_or_default(), b.bool("m_bExactMatch").unwrap_or(false)))
                .collect(),
        },
        "DisConv_IsSpeakerAvailable" => KBranch::Available,
        // (as roshan's r614/blink research decoded their evaluations: 0x00caba70, 0x00cab690, the
        // group branches 0x00cad560 / 0x00cad9d0)
        "DisConv_SpeakerCombatStatus" => KBranch::CombatStatus,
        "DisConv_HasInventoryItem" => KBranch::HasItem {
            item: p.object("m_pItem").filter(|o| *o != 0).map(|o| pkg.obj_name(o).to_string()).unwrap_or_default(),
            class: p.object("m_pItemClass").filter(|o| *o != 0).map(|o| pkg.obj_name(o).to_string()).unwrap_or_default(),
        },
        "DisConv_FactionBranch" => KBranch::Faction {
            initiator: matches!(slot("m_iSpeaker"), 1 | 2),
            factions: struct_array(pkg, p, "m_Branches").iter().map(|b| b.object("m_pFaction").filter(|o| *o != 0).map(|o| pkg.obj_name(o).to_string()).unwrap_or_default()).collect(),
        },
        "DisConv_SpawnerBranch" => KBranch::Spawner {
            initiator: matches!(slot("m_iSpeaker"), 1 | 2),
            spawners: obj_list(pkg, p, "m_Branches").into_iter().map(|o| if o != 0 { pkg.obj_name(o).to_string() } else { String::new() }).collect(),
        },
        "DisConv_CheckSpeakerRelationship" => KBranch::Relationship { a: slot("m_iSpeaker"), b: slot("m_CompareSpeaker") },
        _ => return None,
    })
}

/// What a chain of dialogue nodes says and does, from `start` along first links; a player
/// choice branches (each option's steps follow, ended by `End`).
/// A blurb's voice radius (m: `m_fVoiceRadius`, the class's 3000 uu) and whether its subtitle is
/// a main one (`m_bMainSubtitle`, the class's true), as roshan's r614/blink research read the
/// class defaults.
fn reach_of(p: &Props) -> (f32, bool) {
    (p.float("m_fVoiceRadius").unwrap_or(3000.0) / 100.0, !matches!(p.get("m_bMainSubtitle"), Some(Value::Bool(false))))
}

/// (and the conversation the chain goes on as, if it does)
fn steps_from(pkg: &Package, start: Option<i32>, voices: &HashMap<[u32; 4], Vec<String>>) -> (Vec<crate::format::KDialogStep>, Option<String>) {
    let mut steps = Vec::new();
    let to = walk_steps(pkg, start, voices, &mut steps, &mut HashSet::new());
    (steps, to)
}

/// Walk a chain into `steps`; the conversation it goes on as when it ends at a reference to one
/// (`DisConv_ConversationRef`: the step ending it is then a `Goto` there, not an `End`).
fn walk_steps(pkg: &Package, start: Option<i32>, voices: &HashMap<[u32; 4], Vec<String>>, steps: &mut Vec<crate::format::KDialogStep>, seen: &mut HashSet<i32>) -> Option<String> {
    use crate::format::KDialogStep;
    let mut node = start;
    while let Some(n) = node {
        let cls = pkg.class_name(n);
        // (a reference ends the chain, however many ways come to it: the conversation it names
        // goes on from here; Daud's briefing in The Brigmore Witches goes on to its scene, the
        // scene to Thomas's word and that to the choice to leave)
        if cls == "DisConv_ConversationRef" {
            let p = read_props(pkg, n)?;
            return next_node(pkg, &p).filter(|c| pkg.class_name(*c) == "DisConversation").map(|c| pkg.obj_path(c));
        }
        // (the guards' seventeen passing exchanges come to some 750 steps)
        if !seen.insert(n) || steps.len() > 4000 {
            break;
        }
        let Some(p) = read_props(pkg, n) else { break };
        let guid = |p: &Props, k: &str| match p.get(k) {
            Some(Value::Guid(g)) => Some(format!("{:08x}{:08x}{:08x}{:08x}", g[0], g[1], g[2], g[3])),
            _ => None,
        };
        // (a node's label, passed: remembered by the speakers, `DisConv_SeenDialogLabel`)
        if let Some(l) = p.name("m_Label").filter(|l| *l != "None" && !l.is_empty() && cls != "DisConversation") {
            steps.push(KDialogStep::Label(l.to_string()));
        }
        match cls.as_str() {
            // (a line without words still says its voice, unsubtitled: a grunt)
            "DisConv_Blurb" | "DisConv_NonWord" => {
                let text = match p.get("m_Text") {
                    Some(Value::Str(t)) => Some(t.clone()),
                    _ => None,
                };
                let event = match p.get("m_iBlurbGUID") {
                    Some(Value::Guid(g)) => voices.get(g).and_then(|v| v.first()),
                    _ => None,
                };
                // (one with no voice recorded says nothing and is gone at once, its words not
                // shown, as roshan's r614/blink research decoded it; before, they were, for as
                // long as they take to read)
                if event.is_some() {
                    let speaker = speaker_slot(pkg, &p, p.int("m_iSpeaker").unwrap_or(0));
                    let look = match p.get("m_LookType") {
                        Some(Value::Enum(e)) => match e.trim_start_matches("eDisConvoLookType_") {
                            "HeadAndTorso" => 1,
                            "TurnToFace" => 2,
                            "Head" => 3,
                            "EyesOnly" => 4,
                            "LookAtNothing" => 5,
                            _ => 0,
                        },
                        _ => 0,
                    };
                    let to = p.int("m_SpokenTo").filter(|t| *t >= 0).map_or(-1, |t| speaker_slot(pkg, &p, t));
                    if (to, look) != (-1, 0) {
                        steps.push(KDialogStep::To(to, look));
                    }
                    let (radius, main) = reach_of(&p);
                    if (radius, main) != (30.0, true) {
                        steps.push(KDialogStep::Reach(radius, main));
                    }
                    if let Some(e) = event {
                        steps.push(KDialogStep::Voice(e.clone()));
                    }
                    steps.push(KDialogStep::Line(text.unwrap_or_default(), speaker));
                }
                if let Some(d) = p.float("m_fBlurbEndDelay").filter(|d| *d > 0.0) {
                    steps.push(KDialogStep::Pause(d));
                }
            }
            // (as roshan's r614/blink research decoded it: the matinee plays, or with
            // `m_UsePreviewBlurbsOnly` the editor's preview blurbs linked from output 1, which
            // no shipped soiree sets; output 0 goes on after either)
            "DisConv_Soiree" => {
                let outs: Vec<Option<i32>> = struct_array(pkg, &p, "m_OutputLinks").iter().map(|l| l.object("m_pLink").filter(|o| *o > 0)).collect();
                if matches!(p.get("m_UsePreviewBlurbsOnly"), Some(Value::Bool(true))) {
                    let _ = walk_steps(pkg, outs.get(1).copied().flatten(), voices, steps, seen);
                } else if let Some(g) = guid(&p, "m_SoireeGUID") {
                    steps.push(KDialogStep::Matinee(g));
                }
                node = outs.first().copied().flatten();
                continue;
            }
            "DisConv_KismetActivateRemoteEvent" => {
                if let Some(Value::Name(e)) = p.get("m_EventName") {
                    steps.push(KDialogStep::Remote(e.clone()));
                }
            }
            "DisConv_SetStoryFlag" => {
                if let Some(g) = guid(&p, "m_StoryFlag") {
                    steps.push(KDialogStep::SetFlag(g));
                }
            }
            // the player's view held on a speaker or a thing (the class's 0.4 s blend, its
            // constraints' 4 % of the screen; an actor by where it stands)
            "DisConv_PlayerLookAtSpeaker" | "DisConv_PlayerLookAtActor" => {
                let lc = match p.get("m_LookConstraints") {
                    Some(Value::Struct(_, s)) => Props(s.clone()),
                    _ => Props(Vec::new()),
                };
                let constrained = p.bool("m_bUseLookConstraints").unwrap_or(false);
                let at = if cls == "DisConv_PlayerLookAtActor" {
                    match p.object("m_pLookAtActor").filter(|a| *a > 0).and_then(|a| read_props(pkg, a)).and_then(|a| a.vector("Location")) {
                        Some(loc) => Some(crate::xform::ue_point(loc)),
                        None => {
                            node = next_node(pkg, &p);
                            continue;
                        }
                    }
                } else {
                    None
                };
                steps.push(KDialogStep::LookAt {
                    speaker: (cls == "DisConv_PlayerLookAtSpeaker").then(|| speaker_slot(pkg, &p, p.int("m_iSpeakerToLookAt").unwrap_or(-1))),
                    at,
                    blend: p.float("m_fBlendTime").unwrap_or(0.4),
                    limits: constrained.then(|| [lc.float("m_fMaxYawDelta").unwrap_or(0.0), lc.float("m_fMaxPitchDelta").unwrap_or(0.0)]),
                    zoom: (constrained && lc.bool("m_bUseZoom").unwrap_or(false)).then(|| lc.float("m_fZoomPercentOnScreen").unwrap_or(4.0)),
                    duration: (constrained && lc.bool("m_bUseDuration").unwrap_or(false)).then(|| lc.float("m_fDuration").unwrap_or(0.0)),
                });
            }
            "DisConv_PlayerStopLookAt" => steps.push(KDialogStep::StopLook),
            // the player's answer: each option's own way on
            "DisConv_PlayerChoice" => {
                let texts: Vec<String> = struct_array(pkg, &p, "m_Choices_Static").iter().map(|c| str_of(c, "m_ChoiceText")).collect();
                let links: Vec<Option<i32>> = struct_array(pkg, &p, "m_OutputLinks").iter().map(|l| l.object("m_pLink").filter(|o| *o > 0)).collect();
                let at = steps.len();
                steps.push(KDialogStep::Choice(Vec::new()));
                let mut options = Vec::new();
                for (k, text) in texts.into_iter().enumerate() {
                    let begin = steps.len() as u32;
                    let to = walk_steps(pkg, links.get(k).copied().flatten(), voices, steps, seen);
                    steps.push(to.map_or(KDialogStep::End, KDialogStep::Goto));
                    options.push((text, begin));
                }
                steps[at] = KDialogStep::Choice(options);
                return None;
            }
            // a branch: each output's way (outputs leading the same way share theirs)
            "DisConv_RandomBranch"
            | "DisConv_RandomSequentialBranch"
            | "DisConv_SequentialBranch"
            | "DisConv_CheckStoryFlag"
            | "DisConv_ConversationFired"
            | "DisConv_HadConversation"
            | "DisConv_CheckTaskState"
            | "DisConv_IsObjectiveComplete"
            | "DisConv_HasObjective"
            | "DisConv_CheckSpeakerSuspicionLevel"
            | "DisConv_SpeakerInStoryGroup"
            | "DisConv_IsPossessed"
            | "DisConv_SeenDialogLabel"
            | "DisConv_HasInventoryItemEquipped"
            | "DisConv_SpeakerHasTweaks"
            | "DisConv_IsSpeakerAvailable"
            | "DisConv_SpeakerCombatStatus"
            | "DisConv_HasInventoryItem"
            | "DisConv_FactionBranch"
            | "DisConv_SpawnerBranch"
            | "DisConv_CheckSpeakerRelationship" => {
                use crate::format::KBranch;
                let kind = match cls.as_str() {
                    "DisConv_CheckStoryFlag" => Some(KBranch::StoryFlag(guid(&p, "m_StoryFlag").unwrap_or_default())),
                    "DisConv_ConversationFired" | "DisConv_HadConversation" => Some(KBranch::Fired(p.object("m_pConversation").filter(|c| *c > 0).map(|c| pkg.obj_path(c)).unwrap_or_default())),
                    _ => branch_of(pkg, &cls, &p),
                };
                let Some(kind) = kind else { break };
                let links: Vec<Option<i32>> = struct_array(pkg, &p, "m_OutputLinks").iter().map(|l| l.object("m_pLink").filter(|o| *o > 0)).collect();
                let at = steps.len();
                steps.push(KDialogStep::End);
                let mut begins = vec![None; links.len()];
                for k in 0..links.len() {
                    let Some(link) = links[k] else { continue };
                    if let Some(j) = (0..k).find(|&j| links[j] == Some(link)) {
                        begins[k] = begins[j];
                        continue;
                    }
                    begins[k] = Some(steps.len() as u32);
                    let to = walk_steps(pkg, Some(link), voices, steps, &mut seen.clone());
                    steps.push(to.map_or(KDialogStep::End, KDialogStep::Goto));
                }
                steps[at] = KDialogStep::Branch(kind, begins);
                return None;
            }
            // the chaos level's branches (outputs leading the same way share theirs)
            "DisConv_CompareDarknessLevel" => {
                let links: Vec<Option<i32>> = struct_array(pkg, &p, "m_OutputLinks").iter().map(|l| l.object("m_pLink").filter(|o| *o > 0)).collect();
                let at = steps.len();
                steps.push(KDialogStep::End);
                let mut begins = [None; 3];
                for k in 0..3 {
                    let Some(link) = links.get(k).copied().flatten() else { continue };
                    if let Some(j) = (0..k).find(|&j| links.get(j).copied().flatten() == Some(link)) {
                        begins[k] = begins[j];
                        continue;
                    }
                    begins[k] = Some(steps.len() as u32);
                    // (each its own walk: branches that meet again each say what follows)
                    let to = walk_steps(pkg, Some(link), voices, steps, &mut seen.clone());
                    steps.push(to.map_or(KDialogStep::End, KDialogStep::Goto));
                }
                steps[at] = KDialogStep::Darkness(p.int("m_LevelToCompare").unwrap_or(0), begins);
                return None;
            }
            _ => {}
        }
        node = if cls == "DisConversation" { None } else { next_node(pkg, &p) };
    }
    None
}

/// Where a level's object stands (`Location`, Bevy space).
fn place_of(p: &Props) -> [f32; 3] {
    crate::xform::ue_point(p.vector("Location").unwrap_or([0.0; 3]))
}

/// The spawners with a voice of the level's own (`m_pDialogVoiceData`): each its name and place,
/// and that voice's package (of `levels`) and object. For giving them to a cooked map.
pub fn spawner_voices(levels: &[Arc<Package>]) -> Vec<(String, [f32; 3], usize, i32)> {
    let mut out = Vec::new();
    for (pi, pkg) in levels.iter().enumerate() {
        for i in 1..=pkg.exports.len() as i32 {
            if !pkg.class_name(i).ends_with("Spawner") {
                continue;
            }
            let Some(p) = read_props(pkg, i) else { continue };
            let Some(v) = p.object("m_pDialogVoiceData").filter(|v| *v != 0) else { continue };
            let at = if v > 0 {
                Some((pi, v))
            } else {
                let path = pkg.obj_path(v);
                levels.iter().enumerate().find_map(|(k, l)| (1..=l.exports.len() as i32).find(|&e| l.class_name(e).starts_with("DisDialogVoiceData") && l.obj_path(e) == path).map(|e| (k, e)))
            };
            if let Some((k, e)) = at {
                out.push((pkg.obj_name(i).to_string(), place_of(&p), k, e));
            }
        }
    }
    out
}

/// The one-shot dialogues some of whose further speakers have no character attached: each its
/// actor's name and place, and which of them do. For a cooked map whose lists left those out.
pub fn one_shots_with_gaps(levels: &[Arc<Package>]) -> Vec<(String, [f32; 3], Vec<bool>)> {
    let mut out = Vec::new();
    for pkg in levels {
        for i in 1..=pkg.exports.len() as i32 {
            let cls = pkg.class_name(i);
            if !(cls.starts_with("DisDialogOneShot") || cls.starts_with("DisDLC06DialogOneShot")) {
                continue;
            }
            let Some(p) = read_props(pkg, i) else { continue };
            let has: Vec<bool> = struct_array(pkg, &p, "m_OtherSpeakers").iter().map(|s| s.object("m_pAttachedActor").is_some_and(|a| a > 0)).collect();
            if has.iter().any(|h| !h) {
                out.push((pkg.obj_name(i).to_string(), place_of(&p), has));
            }
        }
    }
    out
}