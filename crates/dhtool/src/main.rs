use anyhow::Result;
use std::path::PathBuf;

mod layout;

/// The game's CookedPCConsole (`DISHONORED_DIR`, else the usual Steam folders).
static COOKED: std::sync::LazyLock<PathBuf> = std::sync::LazyLock::new(|| {
    dhcook::find_cooked_dir().unwrap_or_else(|| PathBuf::from(dhcook::DEFAULT_GAME_DIR).join("DishonoredGame").join("CookedPCConsole"))
});

fn pkg_path(name: &str) -> PathBuf {
    let p = PathBuf::from(name);
    if p.exists() { p } else { COOKED.join(format!("{name}.upk")) }
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("list") => {
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            println!("{} v{}/{} names={} imports={} exports={}", pkg.name, pkg.version, pkg.licensee, pkg.names.len(), pkg.imports.len(), pkg.exports.len());
            let filter = args.get(3).cloned();
            for i in 1..=pkg.exports.len() as i32 {
                let e = &pkg.exports[i as usize - 1];
                let cls = pkg.class_name(i);
                if let Some(f) = &filter { if !cls.eq_ignore_ascii_case(f) { continue; } }
                println!("{:6} {:30} {:9} {:8} fl={:016x} ef={:x} {}", i, cls, e.offset, e.size, e.flags, e.export_flags, pkg.obj_path(i));
            }
        }
        Some("obj") => {
            // dhtool obj <object path> [package to load first]: an object found among the
            // packages, its properties and its archetypes'
            init_classes();
            let assets = dhcook::resolver::Assets::new(COOKED.as_path())?;
            assets.load_globals();
            if let Some(p) = args.get(3).and_then(|n| assets.package(n)) {
                assets.add_search(p);
            }
            let Some(o) = assets.find(&args[2]) else { anyhow::bail!("not found") };
            let (pkg, mut idx) = (o.pkg.clone(), o.idx);
            println!("in {}", pkg.name);
            while idx > 0 {
                println!("== {} [{}]", pkg.obj_path(idx), pkg.class_name(idx));
                if let Ok(od) = upk::read_object(&pkg, idx) { dump_props(&pkg, &od.props, 1); }
                idx = pkg.exports[idx as usize - 1].archetype;
            }
        }
        Some("chain") => {
            // dhtool chain <pkg> <export>: an object's properties, then its archetypes' in turn
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let mut idx: i32 = match args[3].parse() { Ok(i) => i, Err(_) => pkg.find_export(&args[3]).expect("no such export") };
            while idx > 0 {
                println!("== {} [{}]", pkg.obj_path(idx), pkg.class_name(idx));
                if let Ok(od) = upk::read_object(&pkg, idx) { dump_props(&pkg, &od.props, 1); }
                idx = pkg.exports[idx as usize - 1].archetype;
            }
            if idx < 0 { println!("== (import) {}", pkg.obj_path(idx)); }
        }
        Some("supers") => {
            // classes (by name filter) and their super classes
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let f = args.get(3).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            for i in 1..=pkg.exports.len() as i32 {
                let e = &pkg.exports[i as usize - 1];
                if pkg.class_name(i) != "Class" || !pkg.obj_name(i).to_ascii_lowercase().contains(&f) { continue; }
                println!("{} : {}", pkg.obj_name(i), if e.super_ != 0 { pkg.obj_path(e.super_) } else { String::new() });
            }
        }
        Some("imports") => {
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            for (i, imp) in pkg.imports.iter().enumerate() {
                println!("{:6} {}.{} {}", -(i as i32) - 1, imp.class_package, imp.class_name, pkg.obj_path(-(i as i32) - 1));
            }
        }
        Some("classes") => {
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let mut m = std::collections::BTreeMap::new();
            for i in 1..=pkg.exports.len() as i32 { *m.entry(pkg.class_name(i)).or_insert(0) += 1; }
            for (k, v) in m { println!("{v:6} {k}"); }
        }
        Some("hex") => {
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let idx: i32 = args[3].parse()?;
            let d = pkg.export_data(idx)?;
            let n: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(256);
            for (row, chunk) in d[..n.min(d.len())].chunks(16).enumerate() {
                print!("{:06x}: ", row * 16);
                for b in chunk { print!("{b:02x} "); }
                println!();
            }
        }
        Some("props") => {
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let idx: i32 = match args[3].parse() { Ok(i) => i, Err(_) => pkg.find_export(&args[3]).expect("no such export") };
            println!("{} [{}] size={}", pkg.obj_path(idx), pkg.class_name(idx), pkg.exports[idx as usize - 1].size);
            let od = upk::read_object(&pkg, idx)?;
            dump_props(&pkg, &od.props, 1);
            let e = &pkg.exports[idx as usize - 1];
            println!("native data: {} bytes remaining", e.offset + e.size - od.reader.pos);
        }
        Some("meshes") => {
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let (mut ok, mut bad) = (0, 0);
            for i in pkg.exports_of_class("StaticMesh").collect::<Vec<_>>() {
                match upk::mesh::read_static_mesh(&pkg, i) {
                    Ok(m) => { ok += 1; if args.len() > 3 { println!("OK {} ext={:?} v={} i={} uv={} sec={} mats={:?}", pkg.obj_path(i), m.bounds_extent, m.positions.len(), m.indices.len(), m.uvs.len(), m.sections.len(), m.sections.iter().map(|s| pkg.obj_path(s.material)).collect::<Vec<_>>()); } }
                    Err(e) => { bad += 1; println!("FAIL {}: {:#}", pkg.obj_path(i), e); }
                }
            }
            println!("ok={ok} fail={bad}");
        }
        Some("mics") => {
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let mut names = std::collections::BTreeMap::new();
            for i in pkg.exports_of_class("MaterialInstanceConstant").collect::<Vec<_>>() {
                let od = upk::read_object(&pkg, i)?;
                if let Some((c, o, s)) = od.props.array("TextureParameterValues") {
                    for e in upk::props::parse_struct_array(&pkg, o, s, c)? {
                        let n = e.name("ParameterName").unwrap_or("?").to_string();
                        let t = e.object("ParameterValue").map(|t| pkg.obj_path(t)).unwrap_or_default();
                        if args.len() > 3 { println!("{} {} = {}", pkg.obj_path(i), n, t); }
                        *names.entry(n).or_insert(0) += 1;
                    }
                }
            }
            for (k, v) in names { println!("{v:5} {k}"); }
        }
        Some("textures") => {
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let tfc = upk::texture::TfcCache::new(COOKED.as_path());
            let (mut ok, mut bad) = (0, 0);
            let mut fmts = std::collections::BTreeMap::new();
            for i in pkg.exports_of_class("Texture2D").collect::<Vec<_>>() {
                match upk::texture::read_texture2d(&pkg, i, &tfc, 4096) {
                    Ok(t) => { ok += 1; *fmts.entry(t.format_name.clone()).or_insert(0) += 1; if args.len() > 3 { println!("OK {} {} {}x{} mips={}", pkg.obj_path(i), t.format_name, t.mips[0].width, t.mips[0].height, t.mips.len()); } }
                    Err(e) => { bad += 1; println!("FAIL {}: {:#}", pkg.obj_path(i), e); }
                }
            }
            println!("ok={ok} fail={bad} {:?}", fmts);
        }
        Some("texpng") => {
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let tfc = upk::texture::TfcCache::new(COOKED.as_path());
            let idx: i32 = match args[3].parse() { Ok(i) => i, Err(_) => pkg.find_export(&args[3]).expect("no such export") };
            let t = upk::texture::read_texture2d(&pkg, idx, &tfc, 4096)?;
            let m = &t.mips[0];
            let rgba = decode_rgba(t.format, m.width, m.height, &m.data);
            image::save_buffer(&args[4], &rgba, m.width, m.height, image::ColorType::Rgba8)?;
            println!("wrote {} {}x{} {}", args[4], m.width, m.height, t.format_name);
        }
        Some("cook-all") => {
            init_classes();
            let mut opts = dhcook::CookOptions::default();
            if let Some(i) = args.iter().position(|a| a == "--max") { opts.max_texture_size = args[i + 1].parse()?; }
            let root = std::path::PathBuf::from("cache");
            let maps = dhcook::list_maps(COOKED.as_path());
            let total = std::time::Instant::now();
            let mut failed = Vec::new();
            for m in &maps {
                // fresh asset set per map keeps memory bounded
                let assets = dhcook::resolver::Assets::new(COOKED.as_path())?;
                let t = std::time::Instant::now();
                match dhcook::cook_map(&assets, m, &root, opts.clone(), &|_, _| {}) {
                    Ok(_) => println!("{m:40} ok in {:.1}s", t.elapsed().as_secs_f32()),
                    Err(e) => {
                        println!("{m:40} FAILED: {e:#}");
                        failed.push(m.clone());
                    }
                }
            }
            println!("cooked {} maps in {:.1}s, {} failed {:?}", maps.len(), total.elapsed().as_secs_f32(), failed.len(), failed);
            // the movies (those not cooked yet; ffmpeg's Bink decoder)
            let game = COOKED.parent().unwrap().to_path_buf();
            match dhcook::movies::cook_movies(&game, &root, false) {
                Ok(idx) => println!("movies: {} cooked", idx.movies.len()),
                Err(e) => println!("movies: {e:#}"),
            }
        }
        Some("cook-movies") => {
            // dhtool cook-movies [--force]: the Bink movies through ffmpeg (cache/movies)
            let game = COOKED.parent().unwrap().to_path_buf();
            let t = std::time::Instant::now();
            let idx = dhcook::movies::cook_movies(&game, std::path::Path::new("cache"), args.iter().any(|a| a == "--force"))?;
            println!("cooked {} movies in {:.1}s ({} maps, {} subtitled)", idx.movies.len(), t.elapsed().as_secs_f32(), idx.maps.len(), idx.subtitles.len());
        }
        Some("cook") => {
            init_classes();
            let assets = dhcook::resolver::Assets::new(COOKED.as_path())?;
            let mut opts = dhcook::CookOptions::default();
            if args.iter().any(|a| a == "--force") { opts.force = true; }
            if let Some(i) = args.iter().position(|a| a == "--max") { opts.max_texture_size = args[i + 1].parse()?; }
            let root = std::path::PathBuf::from("cache");
            let t = std::time::Instant::now();
            let last = std::sync::Mutex::new(String::new());
            let p = dhcook::cook_map(&assets, &args[2], &root, opts, &|f, msg| {
                let mut l = last.lock().unwrap();
                if *l != msg && !msg.starts_with("Textures") || msg.ends_with("0/") { }
                if *l != msg { *l = msg.to_string(); if !msg.starts_with("Textures") || f >= 0.98 { eprintln!("[{:3.0}%] {msg}", f * 100.0); } }
            })?;
            println!("wrote {} in {:.1}s", p.display(), t.elapsed().as_secs_f32());
        }
        Some("skel") => {
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            for i in pkg.exports_of_class("SkeletalMesh").collect::<Vec<_>>() {
                match dhcook::skeletal::read_skeletal_mesh(&pkg, i) {
                    Ok(m) => {
                        let mut mn = [f32::MAX; 3]; let mut mx = [f32::MIN; 3];
                        for p in &m.positions { for k in 0..3 { mn[k] = mn[k].min(p[k]); mx[k] = mx[k].max(p[k]); } }
                        println!("OK {} verts={} tris={} bones={} secs={} min={:?} max={:?} origin={:?} rot={:?} radius={} lods={:?} factors={:?}", pkg.obj_path(i), m.positions.len(), m.indices.len() / 3, m.bones.len(), m.sections.len(), mn, mx, m.origin, m.rot_origin, m.radius, m.lods.iter().map(|l| (l.positions.len(), l.indices.len() / 3, l.sections.len())).collect::<Vec<_>>(), m.lod_factors);
                        if args.len() > 3 && pkg.obj_path(i).contains(&args[3]) {
                            for (bi, b) in m.bones.iter().enumerate() { println!("   {bi:3} {:30} parent={:3} pos={:?} rot={:?}", b.name, b.parent, b.position, b.rotation); }
                        }
                    }
                    Err(e) => println!("FAIL {}: {e:#}", pkg.obj_path(i)),
                }
            }
        }
        Some("rigcheck") => {
            // dhtool rigcheck <map> <prop rig> <clip>: each joint's model-space place at bind and
            // at the clip's first frame (a rig whose clip tears its mesh: which joints jump)
            let scene: dhcook::format::Scene = serde_json::from_slice(&std::fs::read(format!("cache/maps/{}.json", args[2].to_ascii_lowercase()))?)?;
            let t = *scene.prop_rigs.get(&args[3]).expect("no such rig") as usize;
            let ty = &scene.npc_types[t];
            let sk = &scene.skeletons[ty.skeleton.expect("no skeleton") as usize];
            let n = sk.bones.len();
            let mut rot: Vec<glam::Quat> = sk.bones.iter().map(|b| glam::Quat::from_array(b.rotation).normalize()).collect();
            let mut tr: Vec<glam::Vec3> = sk.bones.iter().map(|b| glam::Vec3::from(b.translation)).collect();
            let model = |rot: &[glam::Quat], tr: &[glam::Vec3], j: usize| {
                let (mut p, mut i) = (glam::Vec3::ZERO, j as i32);
                while i >= 0 && (i as usize) < n {
                    p = rot[i as usize] * p + tr[i as usize];
                    let parent = sk.bones[i as usize].parent;
                    if parent == i { break; }
                    i = parent;
                }
                p
            };
            let bind: Vec<glam::Vec3> = (0..n).map(|j| model(&rot, &tr, j)).collect();
            for &si in &ty.anim_sets {
                let f = dhcook::format::AnimFile::read(&std::path::Path::new("cache").join(&scene.anim_sets[si as usize].file))?;
                let Some(c) = f.clips.iter().find(|c| c.name.eq_ignore_ascii_case(&args[4])) else { continue };
                let idx = |name: &str| sk.bones.iter().position(|b| b.name.eq_ignore_ascii_case(name));
                for k in &c.rotations { if let (Some(j), Some(v)) = (idx(&f.bones[k.bone as usize]), k.values.first()) { rot[j] = glam::Quat::from_array(*v).normalize(); } }
                for k in &c.translations { if let (Some(j), Some(v)) = (idx(&f.bones[k.bone as usize]), k.values.first()) { tr[j] = glam::Vec3::from(*v); } }
                for j in 0..n {
                    let p = model(&rot, &tr, j);
                    println!("{:3} {:24} parent {:3} bind {:>7.3?} posed {:>7.3?} moved {:.3} | local bind t {:>7.3?} r {:>6.3?} posed t {:>7.3?} r {:>6.3?}", j, sk.bones[j].name, sk.bones[j].parent, bind[j].to_array(), p.to_array(), (p - bind[j]).length(), sk.bones[j].translation, sk.bones[j].rotation, tr[j].to_array(), rot[j].to_array());
                }
            }
        }
        Some("audioactions") => {
            // dhtool audioactions [type hex]: how many of each action type the events use; with a
            // type, examples' bytes
            let w = dhcook::audio::Wwise::load(COOKED.as_path())?;
            let all = w.event_actions();
            let mut by: std::collections::BTreeMap<u16, usize> = Default::default();
            for a in &all {
                *by.entry(a.1).or_default() += 1;
            }
            for (t, n) in &by {
                println!("{t:#06x} {n}");
            }
            if let Some(t) = args.get(2).and_then(|s| u16::from_str_radix(s.trim_start_matches("0x"), 16).ok()) {
                for a in all.iter().filter(|a| a.1 == t).take(40) {
                    println!("{:#010x} -> {:#010x}: {}", a.0, a.2, a.3.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "));
                }
            }
        }
        Some("bonetrack") => {
            // dhtool bonetrack <map> <type name part> <clip> <bone> [steps]: the bone's model-space
            // place through the clip (when a climb's camera arrives)
            let scene: dhcook::format::Scene = serde_json::from_slice(&std::fs::read(format!("cache/maps/{}.json", args[2].to_ascii_lowercase()))?)?;
            let ty = scene.npc_types.iter().find(|t| t.name.contains(&args[3])).expect("no such type");
            let sk = &scene.skeletons[ty.skeleton.expect("no skeleton") as usize];
            let n = sk.bones.len();
            let steps: usize = args.get(6).and_then(|s| s.parse().ok()).unwrap_or(20);
            let target = sk.bones.iter().position(|b| b.name.eq_ignore_ascii_case(&args[5])).expect("no such bone");
            for &si in &ty.anim_sets {
                let f = dhcook::format::AnimFile::read(&std::path::Path::new("cache").join(&scene.anim_sets[si as usize].file))?;
                let Some(c) = f.clips.iter().find(|c| c.name.eq_ignore_ascii_case(&args[4])) else { continue };
                let idx = |name: &str| sk.bones.iter().position(|b| b.name.eq_ignore_ascii_case(name));
                let key = |frames: &[u16], fr: f32| -> (usize, f32) {
                    let k = frames.partition_point(|&x| (x as f32) <= fr).saturating_sub(1).min(frames.len().saturating_sub(1));
                    if k + 1 >= frames.len() { return (k, 0.0); }
                    let (a, b) = (frames[k] as f32, frames[k + 1] as f32);
                    (k, ((fr - a) / (b - a).max(1e-6)).clamp(0.0, 1.0))
                };
                for s in 0..=steps {
                    let t = c.duration * s as f32 / steps as f32;
                    let fr = (t * c.rate).min((c.frames.max(1) - 1) as f32);
                    let mut rot: Vec<glam::Quat> = sk.bones.iter().map(|b| glam::Quat::from_array(b.rotation).normalize()).collect();
                    let mut tr: Vec<glam::Vec3> = sk.bones.iter().map(|b| glam::Vec3::from(b.translation)).collect();
                    for k in &c.rotations {
                        let Some(j) = idx(&f.bones[k.bone as usize]) else { continue };
                        let (i, a) = key(&k.frames, fr);
                        let q0 = glam::Quat::from_array(k.values[i]);
                        rot[j] = if a > 0.0 { q0.slerp(glam::Quat::from_array(k.values[i + 1]), a) } else { q0 }.normalize();
                    }
                    for k in &c.translations {
                        let Some(j) = idx(&f.bones[k.bone as usize]) else { continue };
                        let (i, a) = key(&k.frames, fr);
                        let v0 = glam::Vec3::from(k.values[i]);
                        tr[j] = if a > 0.0 { v0.lerp(glam::Vec3::from(k.values[i + 1]), a) } else { v0 };
                    }
                    let (mut p, mut i, mut q) = (glam::Vec3::ZERO, target as i32, glam::Quat::IDENTITY);
                    while i >= 0 && (i as usize) < n {
                        p = rot[i as usize] * p + tr[i as usize];
                        q = rot[i as usize] * q;
                        let parent = sk.bones[i as usize].parent;
                        if parent == i { break; }
                        i = parent;
                    }
                    // (and where its own axes point)
                    println!("{t:.3} {:>8.3?} x {:.3?} y {:.3?} z {:.3?}", p.to_array(), (q * glam::Vec3::X).to_array(), (q * glam::Vec3::Y).to_array(), (q * glam::Vec3::Z).to_array());
                }
                println!("root motion {:?}", c.root_motion);
                break;
            }
        }
        Some("animdump") => {
            // dhtool animdump <file.anim> <clip>: a cooked clip's tracks (bone, keys, value range)
            let f = dhcook::format::AnimFile::read(std::path::Path::new(&args[2]))?;
            // (no clip named: every clip's name)
            if args.len() < 4 {
                for c in &f.clips { println!("{} {:.2}s", c.name, c.duration); }
                return Ok(());
            }
            for c in f.clips.iter().filter(|c| c.name.eq_ignore_ascii_case(&args[3])) {
                println!("{} {:.2}s {} fps {} frames, root motion {:?}", c.name, c.duration, c.rate, c.frames, c.root_motion);
                for t in &c.rotations {
                    let ang: Vec<f32> = t.values.iter().map(|q| { let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt().max(1e-9); 2.0 * (q[3].abs() / n).min(1.0).acos().to_degrees() }).collect();
                    println!("  rot {} keys {} angle {:.2}..{:.2} first {:?}", f.bones[t.bone as usize], t.values.len(), ang.iter().cloned().fold(f32::MAX, f32::min), ang.iter().cloned().fold(f32::MIN, f32::max), t.values.first());
                }
                for t in &c.translations {
                    let mn = t.values.iter().fold([f32::MAX; 3], |a, v| [a[0].min(v[0]), a[1].min(v[1]), a[2].min(v[2])]);
                    let mx = t.values.iter().fold([f32::MIN; 3], |a, v| [a[0].max(v[0]), a[1].max(v[1]), a[2].max(v[2])]);
                    println!("  pos {} keys {} min {:?} max {:?}", f.bones[t.bone as usize], t.values.len(), mn, mx);
                }
            }
        }
        Some("propaudit") => {
            // dhtool propaudit <dir> <out.tsv>: every property the packages under <dir> set, by
            // class: how often, an example value, its different values (what the cook never asks for is
            // told by its name)
            init_classes();
            let found = package_index(&PathBuf::from(&args[2]))?;
            let mut all: std::collections::BTreeMap<(String, String), (u32, String, String, std::collections::BTreeMap<String, u32>)> = Default::default();
            fn walk(pkg: &upk::Package, all: &mut std::collections::BTreeMap<(String, String), (u32, String, String, std::collections::BTreeMap<String, u32>)>, class: &str, prefix: &str, p: &upk::props::Props, at: &str) {
                for (name, v) in p.0.iter().map(|x| (&x.name, &x.value)) {
                    let full = format!("{prefix}{name}");
                    let e = all.entry((class.to_string(), full.clone())).or_insert_with(|| (0, String::new(), String::new(), Default::default()));
                    e.0 += 1;
                    // (its different values, but for what it only points at)
                    if !matches!(v, upk::Value::Array { .. } | upk::Value::Object(_) | upk::Value::Struct(..)) && (e.3.len() < 40 || e.3.contains_key(&format!("{v:?}"))) {
                        *e.3.entry(format!("{v:?}")).or_default() += 1;
                    }
                    if e.1.is_empty() {
                        let mut s = format!("{v:?}");
                        s.truncate(s.char_indices().nth(110).map_or(s.len(), |c| c.0));
                        e.1 = s.replace(['\t', '\n'], " ");
                        e.2 = at.to_string();
                    }
                    match v {
                        upk::Value::Struct(_, sub) => walk(pkg, all, class, &format!("{full}."), &upk::props::Props(sub.clone()), at),
                        // (an array of structs, if it reads as one)
                        upk::Value::Array { count, offset, size } if *count > 0 && size / count >= 24 && prefix.matches('[').count() < 3 => {
                            for sub in upk::props::parse_struct_array(pkg, *offset, *size, *count).unwrap_or_default().iter().filter(|s| !s.0.is_empty()) {
                                walk(pkg, all, class, &format!("{full}[]."), sub, at);
                            }
                        }
                        _ => {}
                    }
                }
            }
            for (n, p) in &found {
                let Ok(pkg) = std::fs::read(p).map_err(anyhow::Error::from).and_then(|b| upk::Package::from_bytes(n.clone(), p.clone(), b)) else { continue };
                for i in 1..=pkg.exports.len() as i32 {
                    let class = pkg.class_name(i);
                    let Ok(od) = upk::read_object(&pkg, i) else { continue };
                    walk(&pkg, &mut all, &class, "", &od.props, &format!("{n}:{}", pkg.obj_path(i)));
                }
            }
            let mut out = String::new();
            for ((c, p), (n, v, at, kinds)) in &all {
                let mut top: Vec<(&String, &u32)> = kinds.iter().collect();
                top.sort_by(|a, b| b.1.cmp(a.1));
                let top = top.iter().take(8).map(|(v, n)| format!("{} x{n}", v.chars().take(40).collect::<String>())).collect::<Vec<_>>().join(" | ").replace(['\t', '\n'], " ");
                out.push_str(&format!("{c}\t{p}\t{n}\t{v}\t{at}\t{}\t{top}\n", kinds.len()));
            }
            std::fs::write(&args[3], out)?;
            println!("{} properties of {} packages", all.len(), found.len());
        }
        Some("animfit") => {
            // dhtool animfit <pkg>...: the anim sets with sequences of fewer Edge joints than the
            // set has tracks: how many of each, and the tracks in the set's order
            init_classes();
            for name in &args[2..] {
                let pkg = upk::Package::open(&pkg_path(name))?;
                for i in pkg.exports_of_class("AnimSet").collect::<Vec<_>>() {
                    let Ok(od) = upk::read_object(&pkg, i) else { continue };
                    let mut tracks = Vec::new();
                    if let Some((n, offset, _)) = od.props.array("TrackBoneNames") {
                        let mut r = upk::Reader::at(&pkg.data, offset);
                        for _ in 0..n {
                            tracks.push(pkg.read_name(&mut r)?);
                        }
                    }
                    let mut count: std::collections::BTreeMap<usize, Vec<String>> = Default::default();
                    for s in upk::props::object_array(&pkg, &od.props, "Sequences") {
                        let Ok(so) = upk::read_object(&pkg, s) else { continue };
                        let mut r = so.reader;
                        let (Ok(_), Ok(len)) = (r.i32(), r.i32()) else { continue };
                        let Ok(blob) = r.bytes(len.max(0) as usize) else { continue };
                        let Ok(a) = dhcook::edge::EdgeAnim::decode(blob) else { continue };
                        count.entry(a.num_joints).or_default().push(so.props.name("SequenceName").unwrap_or("").to_string());
                    }
                    if count.keys().any(|n| *n != tracks.len()) {
                        println!("{} tracks {} joints {:?}", pkg.obj_path(i), tracks.len(), count.iter().map(|(n, s)| (*n, s.len(), s.first().cloned().unwrap_or_default())).collect::<Vec<_>>());
                        println!("    {}", tracks.join(" "));
                        println!("    {}", count.iter().flat_map(|(n, s)| s.iter().map(move |s| format!("{s}={n}"))).collect::<Vec<_>>().join(" "));
                    }
                }
            }
        }
        Some("animscan") => {
            // dhtool animscan <pkg>...: decode every Edge AnimSequence, report odd channels
            init_classes();
            let (mut n, mut fails, mut with_s, mut with_u, mut q48) = (0, 0, 0, 0, 0);
            for name in &args[2..] {
                let pkg = upk::Package::open(&pkg_path(name))?;
                for i in pkg.exports_of_class("AnimSequence").collect::<Vec<_>>() {
                    let Ok(so) = upk::read_object(&pkg, i) else { continue };
                    let mut r = so.reader;
                    let (Ok(_), Ok(len)) = (r.i32(), r.i32()) else { continue };
                    let Ok(blob) = r.bytes(len.max(0) as usize) else { continue };
                    if blob.len() < 0x60 { continue; }
                    n += 1;
                    let c = |k: usize| u16::from_le_bytes([blob[0x16 + 2 * k], blob[0x17 + 2 * k]]);
                    if c(2) + c(6) > 0 { with_s += 1; if with_s <= 5 { println!("scale: {} {}", name, pkg.obj_path(i)); } }
                    if c(3) + c(7) > 0 { with_u += 1; if with_u <= 5 { println!("user: {} {}", name, pkg.obj_path(i)); } }
                    if blob[0x26] & 1 == 0 { q48 += 1; }
                    if let Err(e) = dhcook::edge::EdgeAnim::decode(blob) { fails += 1; if fails <= 5 { println!("FAIL {} {}: {e:#}", name, pkg.obj_path(i)); } }
                }
            }
            println!("sequences={n} fails={fails} scale={with_s} user={with_u} q48={q48}");
        }
        Some("structs") => {
            // dhtool structs <pkg> <export> <array prop>: an array of structs, element by element
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let idx: i32 = args[3].parse()?;
            let od = upk::read_object(&pkg, idx)?;
            if let Some((c, off, sz)) = od.props.array(&args[4]) {
                for (i, e) in upk::props::parse_struct_array(&pkg, off, sz, c)?.iter().enumerate() {
                    println!("[{i}]");
                    dump_props(&pkg, e, 1);
                }
            }
        }
        Some("names") => {
            // dhtool names <pkg>: the name table
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            for (i, n) in pkg.names.iter().enumerate() {
                println!("{i} {n}");
            }
        }
        Some("dumpexport") => {
            // dhtool dumpexport <pkg> <export> <out>: raw (decompressed) export bytes
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let idx: i32 = args[3].parse()?;
            std::fs::write(&args[4], pkg.export_data(idx)?)?;
        }
        Some("sm3all") => {
            // dhtool sm3all [filter]: translate every shader of the reference shader cache to
            // WGSL and validate it; writes failures to cache/debug/sm3_fail.txt
            let pkg = upk::Package::open(&pkg_path("RefShaderCache-PC-D3D-SM3"))?;
            let idx = pkg.exports_of_class("ShaderCache").next().expect("no ShaderCache");
            let e = &pkg.exports[idx as usize - 1];
            let data = pkg.export_data(idx)?;
            let recs = dhcook::shadercache::records(data, &pkg.names, e.offset)?;
            let filter = args.get(2).cloned().unwrap_or_default();
            let mut stats: std::collections::BTreeMap<String, (u32, u32, u32)> = Default::default();
            let mut fails = String::new();
            let mut first_err: std::collections::BTreeMap<String, u32> = Default::default();
            for r in &recs {
                if !r.ty.contains(&filter) {
                    continue;
                }
                let st = stats.entry(r.ty.clone()).or_default();
                st.0 += 1;
                let code = &data[r.code.clone()];
                let res = dhcook::sm3::parse(code).map_err(|e| format!("parse: {e}")).and_then(|sh| {
                    let (body, iface) = dhcook::sm3::translate(&sh, "sm3_").map_err(|e| format!("translate: {e}"))?;
                    let m = dhcook::sm3::standalone_module(&sh, &body, &iface);
                    dhcook::sm3::validate(&m).map(|_| ()).map_err(|e| format!("naga: {e}
{m}"))
                });
                match res {
                    Ok(()) => st.1 += 1,
                    Err(msg) => {
                        st.2 += 1;
                        let key: String = msg.lines().next().unwrap_or("").chars().take(100).collect();
                        let n = first_err.entry(key).or_default();
                        if *n < 2 {
                            fails.push_str(&format!("==== {} {:02x?}
{msg}
", r.ty, r.guid));
                        }
                        *n += 1;
                    }
                }
            }
            let (mut t, mut ok) = (0, 0);
            for (ty, (n, k, _)) in &stats {
                t += n;
                ok += k;
                if k < n {
                    println!("{ty}: {k}/{n}");
                }
            }
            println!("total {ok}/{t} valid");
            for (k, n) in &first_err {
                println!("{n:6} {k}");
            }
            std::fs::write("cache/debug/sm3_fail.txt", fails)?;
        }
        Some("sm3dump") => {
            // dhtool sm3dump <type filter> [n] [ctab]: WGSL of the n-th matching shader, or with
            // "ctab" a census of constant-table names over all matches
            let pkg = upk::Package::open(&pkg_path("RefShaderCache-PC-D3D-SM3"))?;
            let idx = pkg.exports_of_class("ShaderCache").next().expect("no ShaderCache");
            let e = &pkg.exports[idx as usize - 1];
            let data = pkg.export_data(idx)?;
            let recs = dhcook::shadercache::records(data, &pkg.names, e.offset)?;
            let filter = &args[2];
            // the n-th match, or "has:<ctab name>" for the first one using that constant
            let has = args.get(3).and_then(|s| s.strip_prefix("has:")).map(|s| s.to_string());
            let nth: usize = if has.is_some() { 0 } else { args.get(3).map(|s| s.parse()).transpose()?.unwrap_or(0) };
            let census = args.get(4).map(|s| s == "ctab").unwrap_or(false);
            let mut names: std::collections::BTreeMap<String, u32> = Default::default();
            let mut k = 0;
            for r in recs.iter().filter(|r| r.ty == *filter || (filter.ends_with('*') && r.ty.starts_with(&filter[..filter.len() - 1]))) {
                let sh = dhcook::sm3::parse(&data[r.code.clone()])?;
                if census {
                    for c in &sh.ctab {
                        *names.entry(format!("{} [{}]", c.name, ["bool", "int", "float", "sampler"][c.set.min(3) as usize])).or_default() += 1;
                    }
                    k += 1;
                    continue;
                }
                if let Some(h) = &has {
                    if !sh.ctab.iter().any(|c| c.name == *h) {
                        continue;
                    }
                }
                if k == nth {
                    println!("// {} {:02x?}", r.ty, r.guid);
                    for c in &sh.ctab {
                        println!("// ctab {} set {} reg {} count {}", c.name, c.set, c.reg, c.count);
                    }
                    for d in &sh.decls {
                        println!("// dcl ty {} reg {} usage {} index {} tex {} mask {:x}", d.ty, d.reg, d.usage, d.index, d.tex, d.mask);
                    }
                    let (body, iface) = dhcook::sm3::translate(&sh, "sm3_")?;
                    println!("{}", dhcook::sm3::standalone_module(&sh, &body, &iface));
                    break;
                }
                k += 1;
            }
            if census {
                println!("{k} shaders");
                let mut v: Vec<_> = names.into_iter().collect();
                v.sort_by(|a, b| b.1.cmp(&a.1));
                for (n, c) in v {
                    println!("{c:6} {n}");
                }
            }
        }
        Some("shadertypes") => {
            // dhtool shadertypes: how many shader maps have each (vertex factory, shader type)
            let lib = dhcook::shadercache::CookedLibrary::read(std::path::Path::new("cache/shaders.bin"))?;
            let mut count: std::collections::BTreeMap<(String, String), u32> = Default::default();
            for m in &lib.maps {
                for (vf, list) in &m.mesh_maps {
                    for (t, _) in list {
                        *count.entry((vf.clone(), t.clone())).or_default() += 1;
                    }
                }
            }
            println!("{} maps", lib.maps.len());
            for ((vf, t), n) in count {
                println!("{n:6} {vf} {t}");
            }
        }
        Some("ue3progs") => {
            // dhtool ue3progs [map index] [out.wgsl]: assemble the base pass programs of every
            // shader map (local vertex factory, each light-map policy) in standalone form and
            // validate them; with an index, write that map's program
            let assets = dhcook::resolver::Assets::new(COOKED.as_path())?;
            let lib = dhcook::shader_library(&assets).expect("no shader cache");
            let cooked = dhcook::shadercache::CookedLibrary::from_library(lib);
            let only: Option<usize> = args.get(2).map(|s| s.parse()).transpose()?;
            let (mut ok, mut bad, mut missing) = (0, 0, 0);
            let mut unknown: std::collections::BTreeMap<String, u32> = Default::default();
            let mut errors: std::collections::BTreeMap<String, u32> = Default::default();
            let mut fails = String::new();
            for (mi, map) in cooked.maps.iter().enumerate() {
                if only.is_some_and(|o| o != mi) {
                    continue;
                }
                for policy in [dhcook::ue3prog::Policy::DirectionalLightMap, dhcook::ue3prog::Policy::NoLightMap, dhcook::ue3prog::Policy::BloomPart] {
                    let (vst, pst) = policy.shader_types();
                    let (Some(vg), Some(pg)) = (map.shader("FLocalVertexFactory", vst), map.shader("FLocalVertexFactory", pst)) else {
                        missing += 1;
                        continue;
                    };
                    let (Some(vc), Some(pc)) = (cooked.code.get(&vg), cooked.code.get(&pg)) else {
                        missing += 1;
                        continue;
                    };
                    let platform = if args.get(3).is_some() { dhcook::ue3prog::Platform::Bevy } else { dhcook::ue3prog::Platform::Standalone };
                    let sun = (|| {
                        let (lv, lp) = dhcook::ue3prog::Policy::SUN;
                        Some((cooked.code.get(&map.shader("FLocalVertexFactory", lv)?)?.as_slice(), cooked.code.get(&map.shader("FLocalVertexFactory", lp)?)?.as_slice()))
                    })()
                    .filter(|_| policy != dhcook::ue3prog::Policy::BloomPart);
                    match dhcook::ue3prog::build(map, vc, pc, sun, platform) {
                        Ok(p) => {
                            for u in &p.unknown {
                                *unknown.entry(u.clone()).or_default() += 1;
                            }
                            if let Some(out) = args.get(3) {
                                std::fs::write(out, &p.wgsl)?;
                                println!("wrote {out} ({} {:?})", map.name, policy);
                                return Ok(());
                            }
                            match dhcook::sm3::validate(&p.wgsl) {
                                Ok(_) => ok += 1,
                                Err(e) => {
                                    bad += 1;
                                    let key: String = e.lines().next().unwrap_or("").chars().take(120).collect();
                                    let n = errors.entry(key).or_default();
                                    if *n < 1 {
                                        fails.push_str(&format!("==== map {mi} {} {:?}\n{e}\n{}\n", map.name, policy, p.wgsl));
                                    }
                                    *n += 1;
                                }
                            }
                        }
                        Err(e) => {
                            bad += 1;
                            *errors.entry(format!("build: {e}")).or_default() += 1;
                        }
                    }
                }
            }
            println!("programs: {ok} valid, {bad} invalid, {missing} without shaders");
            for (k, n) in &errors {
                println!("{n:6} {k}");
            }
            println!("unknown constants:");
            for (k, n) in &unknown {
                println!("{n:6} {k}");
            }
            std::fs::write("cache/debug/ue3prog_fail.txt", fails)?;
        }
        Some("meshinfo") => {
            // dhtool meshinfo <cooked .mesh>: attribute counts
            let m = dhcook::format::MeshFile::read(std::path::Path::new(&args[2]))?;
            // (with a vertex x past ARG3: the joints the outermost vertices follow, an arm's)
            if let Some(xmin) = args.get(3).and_then(|v| v.parse::<f32>().ok()) {
                let mut w: std::collections::BTreeMap<u16, f32> = Default::default();
                for (v, p) in m.positions.iter().enumerate() {
                    if p[0].abs() > xmin || p[2].abs() > xmin {
                        for k in 0..4 { *w.entry(m.joints[v][k]).or_default() += m.weights[v][k]; }
                    }
                }
                let mut top: Vec<_> = w.into_iter().filter(|x| x.1 > 0.0).collect();
                top.sort_by(|a, b| b.1.total_cmp(&a.1));
                println!("outer joints {:?}", &top[..top.len().min(8)]);
            }
            println!(
                "positions {} normals {} tangents {} uv0 {} uv1 {} colors {} joints {} sections {:?}",
                m.positions.len(), m.normals.len(), m.tangents.len(), m.uv0.len(), m.uv1.len(), m.colors.len(), m.joints.len(), m.sections
            );
            // each section's joints (by the weight they carry) and its extent
            if !m.joints.is_empty() {
                for (si, (first, count)) in m.sections.iter().enumerate() {
                    let mut w: std::collections::BTreeMap<u16, f32> = Default::default();
                    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
                    for &i in &m.indices[*first as usize..(*first + *count) as usize] {
                        let v = i as usize;
                        for k in 0..4 {
                            *w.entry(m.joints[v][k]).or_default() += m.weights[v][k];
                        }
                        for a in 0..3 {
                            lo[a] = lo[a].min(m.positions[v][a]);
                            hi[a] = hi[a].max(m.positions[v][a]);
                        }
                    }
                    let mut top: Vec<_> = w.into_iter().filter(|x| x.1 > 0.0).collect();
                    top.sort_by(|a, b| b.1.total_cmp(&a.1));
                    top.truncate(5);
                    println!("  section {si}: {} tris, joints {:?}, box {:?}..{:?}", count / 3, top, lo, hi);
                }
            }
        }
        Some("cook-audio") => {
            // dhtool cook-audio: every Wwise event and its media into cache/audio
            let t = std::time::Instant::now();
            let idx = dhcook::audio::cook(COOKED.as_path(), std::path::Path::new("cache"), &|f, m| eprintln!("[{:3.0}%] {m}", f * 100.0))?;
            println!("{} events, {} media in {:.1}s", idx.events.len(), idx.media.len(), t.elapsed().as_secs_f32());
        }
        Some("audioevent") => {
            // dhtool audioevent <name>: what an event plays
            let w = dhcook::audio::Wwise::load(COOKED.as_path())?;
            let id = args[2].parse::<u32>().unwrap_or_else(|_| dhcook::audio::fnv(&args[2]));
            println!("{:#x} {:?}", id, w.event(id));
        }
        Some("cook-ui") => {
            // dhtool cook-ui: fonts (and later the Scaleform art) into cache/ui
            let root = std::path::Path::new("cache");
            for p in dhcook::cook_ui(COOKED.as_path(), root)? {
                println!("{}", p.display());
            }
        }
        Some("cook-gamedata") => {
            // dhtool cook-gamedata: powers, attributes, charms, upgrades, stores -> cache/game
            init_classes();
            let root = std::path::Path::new("cache");
            dhcook::gamedata::cook(COOKED.as_path(), root)?;
        }
        Some("swfdump") => {
            // dhtool swfdump <pkg> <export> <out>: a SwfMovie's raw GFx data
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let idx: i32 = match args[3].parse() { Ok(i) => i, Err(_) => pkg.find_export(&args[3]).expect("no such export") };
            let od = upk::read_object(&pkg, idx)?;
            let (c, off, _) = od.props.array("RawData").expect("no RawData");
            std::fs::write(&args[4], &pkg.data[off..off + c])?;
        }
        Some("fnvnames") => {
            // dhtool fnvnames <hex hash>...: names in any package whose Wwise id (FNV) is one of these
            let want: Vec<u32> = args[2..].iter().filter_map(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok()).collect();
            let mut seen = std::collections::HashSet::new();
            for e in std::fs::read_dir(&*COOKED)?.flatten() {
                let p = e.path();
                if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("upk") || x.eq_ignore_ascii_case("u")) {
                    continue;
                }
                let Ok(pkg) = upk::Package::open(&p) else { continue };
                for n in &pkg.names {
                    if seen.insert(n.to_ascii_lowercase()) && want.contains(&dhcook::audio::fnv(n)) {
                        println!("{:#010x} {} ({})", dhcook::audio::fnv(n), n, p.file_name().unwrap().to_string_lossy());
                    }
                }
            }
        }
        Some("findname") => {
            // dhtool findname <pkg> <name>: exports whose data holds the name (an FName: its index
            // then number 0), with the offsets
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let Some(ni) = pkg.names.iter().position(|n| n.eq_ignore_ascii_case(&args[3])) else { anyhow::bail!("no such name") };
            let mut pat = (ni as i32).to_le_bytes().to_vec();
            pat.extend_from_slice(&0i32.to_le_bytes());
            for i in 1..=pkg.exports.len() as i32 {
                let Ok(d) = pkg.export_data(i) else { continue };
                let hits: Vec<usize> = d.windows(8).enumerate().filter(|(_, w)| *w == pat.as_slice()).map(|(k, _)| k).collect();
                if !hits.is_empty() {
                    println!("{:6} [{}] {} at {:?}", i, pkg.class_name(i), pkg.obj_path(i), hits);
                }
            }
        }
        Some("layout") => {
            // dhtool layout <pkg> <class or struct path>: its properties' native offsets
            init_classes();
            let mut l = layout::Layouter::new();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let idx = pkg.find_export(&args[3]).expect("no such export");
            let (fields, size, align) = l.layout(&args[2], idx);
            for f in &fields {
                let bit = f.bit.map(|b| format!(" bit {b}")).unwrap_or_default();
                let dim = if f.dim > 1 { format!("[{}]", f.dim) } else { String::new() };
                println!("{:#06x} {:<18} {}{dim}{bit}", f.offset, f.kind, f.name);
            }
            println!("size {size:#x} align {align}");
        }
        Some("findref") => {
            // dhtool findref <pkg> <export path or index>: exports whose data holds its index (a
            // script's bytecode naming a property or object), with the offsets
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let target: i32 = match args[3].parse() { Ok(i) => i, Err(_) => pkg.find_export(&args[3]).expect("no such export") };
            let pat = target.to_le_bytes();
            for i in 1..=pkg.exports.len() as i32 {
                let Ok(d) = pkg.export_data(i) else { continue };
                let hits: Vec<usize> = d.windows(4).enumerate().filter(|(_, w)| *w == pat.as_slice()).map(|(k, _)| k).collect();
                if !hits.is_empty() && i != target {
                    println!("{:6} [{}] {} at {:?}", i, pkg.class_name(i), pkg.obj_path(i), hits);
                }
            }
        }
        Some("findprop") => {
            // dhtool findprop <pkg> <property>: exports that set a property
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            for i in 1..=pkg.exports.len() as i32 {
                let Ok(od) = upk::read_object(&pkg, i) else { continue };
                // Static-array overrides may only set a nonzero index (for example
                // bolt ammunition uses m_AmmoRanges[2]); get() only checks index zero.
                if od.props.0.iter().any(|p| p.name == args[3]) {
                    println!("{:6} [{}] {}", i, pkg.class_name(i), pkg.obj_path(i));
                    let one = upk::Props(od.props.0.iter().filter(|p| p.name == args[3]).cloned().collect());
                    dump_props(&pkg, &one, 1);
                }
            }
        }
        Some("audionode") => {
            // dhtool audionode <id|name> [depth]: a Wwise object and what it references
            let w = dhcook::audio::Wwise::load(COOKED.as_path())?;
            let id = args[2].parse::<u32>().unwrap_or_else(|_| dhcook::audio::fnv(&args[2]));
            let depth: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2);
            fn show(w: &dhcook::audio::Wwise, id: u32, d: usize, max: usize) {
                let pad = "  ".repeat(d);
                let Some((kind, children, actions, data)) = w.node_debug(id) else {
                    println!("{pad}{id:#x} (missing)");
                    return;
                };
                println!("{pad}{id:#x} kind {kind} children {:x?} actions {:x?} ({} bytes)", children, actions, data.len());
                for row in data.chunks(32).take(std::env::var("DH_ROWS").ok().and_then(|s| s.parse().ok()).unwrap_or(12)) {
                    println!("{pad}  {}", row.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "));
                }
                if d < max {
                    for c in actions.iter().chain(children.iter()) {
                        show(w, *c, d + 1, max);
                    }
                }
            }
            show(&w, id, 0, depth);
        }
        Some("posdump") => {
            // dhtool posdump: sound objects' bytes from their positioning on, a sample of each
            // leading pattern, the failures first
            let w = dhcook::audio::Wwise::load(COOKED.as_path())?;
            let mut v = w.positioning_bytes();
            v.sort_by_key(|x| (x.2, x.3.get(..4).map(|b| b.to_vec())));
            let mut shown: std::collections::HashMap<(bool, Vec<u8>), usize> = Default::default();
            for (id, kind, ok, b) in &v {
                let key = (*ok, b.iter().take(if b.first() == Some(&0) { 1 } else { 3 }).copied().collect::<Vec<u8>>());
                let c = shown.entry(key).or_default();
                *c += 1;
                if *c <= 3 {
                    println!("{} {id:#010x} k{kind} {}", if *ok { "ok  " } else { "FAIL" }, b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" "));
                }
            }
            let mut keys: Vec<_> = shown.into_iter().collect();
            keys.sort();
            for ((ok, k), c) in keys {
                println!("{} {:02x?}: {c}", if ok { "ok" } else { "FAIL" }, k);
            }
        }
        Some("rtpcrejects") => {
            // dhtool rtpcrejects <kind>: objects whose NodeBaseParams the RTPC reader rejects
            let w = dhcook::audio::Wwise::load(COOKED.as_path())?;
            let mut v = w.rtpc_rejects(args[2].parse()?);
            v.sort_by_key(|x| x.3.len());
            for (id, start, end, d) in v.iter().step_by((v.len() / 8).max(1)).take(8) {
                println!("{id:#010x} start {start} end {end:?} len {}", d.len());
                for row in d.chunks(32).take(4) {
                    println!("  {}", row.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "));
                }
            }
        }
        Some("rtpcs") => {
            // dhtool rtpcs [name]: the RTPC curves on the sound objects (of one game parameter)
            let w = dhcook::audio::Wwise::load(COOKED.as_path())?;
            for (kind, nine, eight, none) in w.rtpc_coverage() {
                println!("NodeBaseParams kind {kind}: {nine} with 9-byte advanced settings, {eight} with 8, {none} unread");
            }
            let only = args.get(2).map(|s| s.parse::<u32>().unwrap_or_else(|_| dhcook::audio::fnv(s)));
            let mut by: std::collections::BTreeMap<(u32, u32), Vec<(f32, f32, u8)>> = Default::default();
            for (id, kind, curves) in w.rtpc_curves() {
                for c in curves {
                    let (lo, hi) = c.points.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
                    by.entry((c.rtpc, c.param)).or_default().push((lo, hi, c.scaling));
                    if only == Some(c.rtpc) {
                        println!("{id:#x} kind {kind} param {} scaling {} {:?}", c.param, c.scaling, c.points);
                    }
                }
            }
            if only.is_none() {
                for ((r, p), v) in &by {
                    let lo = v.iter().map(|x| x.0).fold(f32::MAX, f32::min);
                    let hi = v.iter().map(|x| x.1).fold(f32::MIN, f32::max);
                    let sc: std::collections::BTreeSet<u8> = v.iter().map(|x| x.2).collect();
                    println!("rtpc {r:#010x} param {p:2}: {} curves, y {lo:.2}..{hi:.2} scaling {sc:?}", v.len());
                }
            }
        }
        Some("cook-shaders") => {
            // dhtool cook-shaders: rewrite cache/shaders.bin
            let assets = dhcook::resolver::Assets::new(COOKED.as_path())?;
            dhcook::cook_shader_library(&assets, std::path::Path::new("cache"), true)?;
        }
        Some("gsdump") => {
            // dhtool gsdump [name]: list the global shader cache, or translate one shader
            let d = std::fs::read(COOKED.join("GlobalShaderCache-PC-D3D-SM3.bin"))?;
            let shaders = dhcook::shadercache::global_shaders(&d)?;
            match args.get(2) {
                None => {
                    for g in &shaders {
                        println!("{} freq {} {} bytes", g.name, g.frequency, g.code.len());
                    }
                }
                Some(n) => {
                    for g in shaders.iter().filter(|g| g.name == *n) {
                        let sh = dhcook::sm3::parse(&g.code)?;
                        println!("// {} {:02x?}", g.name, g.guid);
                        for c in &sh.ctab {
                            println!("// ctab {} set {} reg {} count {}", c.name, c.set, c.reg, c.count);
                        }
                        for dc in &sh.decls {
                            println!("// dcl ty {} reg {} usage {} index {} tex {} mask {:x}", dc.ty, dc.reg, dc.usage, dc.index, dc.tex, dc.mask);
                        }
                        let (body, iface) = dhcook::sm3::translate(&sh, "sm3_")?;
                        println!("{}", dhcook::sm3::standalone_module(&sh, &body, &iface));
                    }
                }
            }
        }
        Some("mattex") => {
            // dhtool mattex <pkg> <material export>: the textures its compiled resource samples
            // (`UniformExpressionTextures`, in the shader's Texture2D_N order)
            let pkg = std::sync::Arc::new(upk::Package::open(&pkg_path(&args[2]))?);
            let idx: i32 = match args[3].parse() { Ok(i) => i, Err(_) => pkg.find_export(&args[3]).expect("no such export") };
            let o = dhcook::resolver::Obj { pkg: pkg.clone(), idx };
            match dhcook::materials::material_resource(&o) {
                Some(r) => {
                    for (i, t) in r.textures.iter().enumerate() {
                        println!("Texture2D_{i}: {}", if *t != 0 { pkg.obj_path(*t) } else { "-".into() });
                    }
                }
                None => println!("no material resource"),
            }
        }
        Some("postshader") => {
            // dhtool postshader <name part|map index> [print]: post-process materials as
            // full-screen passes (`ue3prog::build_post`), validated with naga
            let lib = dhcook::shadercache::CookedLibrary::read(&std::path::Path::new("cache").join("shaders.bin"))?;
            let ty = "TPpMaterialPixelShader<FPpMaterialLinearSpaceMeshPolicy>";
            let part = args[2].to_ascii_lowercase();
            for (i, m) in lib.maps.iter().enumerate() {
                if part.parse::<usize>().ok() != Some(i) && !m.name.to_ascii_lowercase().contains(&part) {
                    continue;
                }
                let Some(g) = m.shader("FLocalVertexFactory", ty) else { continue };
                let Some(code) = lib.code.get(&g) else { continue };
                match dhcook::ue3prog::build_post(m, code) {
                    Ok(p) => {
                        let v = dhcook::sm3::validate(&p.wgsl);
                        println!("map {i} {}: {} unknown {:?}", m.name, if v.is_ok() { "ok" } else { "INVALID" }, p.unknown);
                        if let Err(e) = v {
                            println!("{e}");
                        }
                        if args.get(3).map(|s| s.as_str()) == Some("print") {
                            println!("{}", p.wgsl);
                        }
                    }
                    Err(e) => println!("map {i} {}: {e:#}", m.name),
                }
            }
        }
        Some("global") => {
            // dhtool global <name part>: the original's global shaders of that name, translated to
            // WGSL
            let d = std::fs::read(COOKED.join("GlobalShaderCache-PC-D3D-SM3.bin"))?;
            for s in dhcook::shadercache::global_shaders(&d)?.iter().filter(|s| s.name.contains(args[2].as_str())) {
                let sh = dhcook::sm3::parse(&s.code)?;
                println!("// {}", s.name);
                for c in &sh.ctab {
                    println!("// ctab {} set {} reg {} count {}", c.name, c.set, c.reg, c.count);
                }
                let (body, _) = dhcook::sm3::translate(&sh, "sm3_")?;
                println!("{body}");
            }
        }
        Some("enum") => {
            // dhtool enum <pkg> <enum name...>: an enum's values, in order
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            for name in &args[3..] {
                println!("{name}: {:?}", dhcook::gamedata::enum_names(&pkg, name));
            }
        }
        Some("findmap") => {
            // dhtool findmap <name part>: the cooked shader maps of materials whose name holds
            // it, with their shaders (non-mesh ones, and the vertex factories of mesh ones)
            let lib = dhcook::shadercache::CookedLibrary::read(&std::path::Path::new("cache").join("shaders.bin"))?;
            let part = args[2].to_ascii_lowercase();
            for (i, m) in lib.maps.iter().enumerate() {
                if !m.name.to_ascii_lowercase().contains(&part) {
                    continue;
                }
                println!("map {i}: {} ({} params)", m.name, dhcook::shadercache::param_nodes(m).len());
                for (t, g) in &m.shaders {
                    println!("    {t} ({} bytes)", lib.code.get(g).map(|c| c.len()).unwrap_or(0));
                }
                for (vf, list) in &m.mesh_maps {
                    println!("    {vf}: {}", list.iter().map(|(t, _)| t.as_str()).filter(|t| t.contains("Pp") || t.contains("BasePassPixel")).collect::<Vec<_>>().join(", "));
                }
            }
        }
        Some("mapshader") => {
            // dhtool mapshader <map index> [vertex factory part] [shader type part]: a cooked
            // material shader map's shaders, or one translated to WGSL
            let lib = dhcook::shadercache::CookedLibrary::read(&std::path::Path::new("cache").join("shaders.bin"))?;
            let i: usize = args[2].parse()?;
            let m = &lib.maps[i];
            println!("// map {i}: {}", m.name);
            if args.get(3).map(|s| s.as_str()) == Some("exprs") {
                for (k, e) in m.pixel.vectors.iter().enumerate() { println!("pixel vector {k}: {e:?}"); }
                for (k, e) in m.pixel.scalars.iter().enumerate() { println!("pixel scalar {k}: {e:?}"); }
                for (k, e) in m.pixel.textures.iter().enumerate() { println!("pixel texture {k}: {e:?}"); }
                return Ok(());
            }
            let (vfw, tyw) = (args.get(3).cloned().unwrap_or_default(), args.get(4).cloned());
            // (vertex factory "-": the map's non-mesh shaders)
            let plain = [("-".to_string(), m.shaders.clone())];
            let lists: &[(String, Vec<(String, [u8; 16])>)] = if vfw == "-" { &plain } else { &m.mesh_maps };
            for (vf, list) in lists {
                if !vf.contains(vfw.as_str()) {
                    continue;
                }
                for (ty, g) in list {
                    match &tyw {
                        None => println!("{vf} {ty}"),
                        Some(t) if ty.contains(t.as_str()) => {
                            let Some(code) = lib.code.get(g) else { continue };
                            let sh = dhcook::sm3::parse(code)?;
                            println!("// {vf} {ty}");
                            for c in &sh.ctab {
                                println!("// ctab {} set {} reg {} count {}", c.name, c.set, c.reg, c.count);
                            }
                            for dc in &sh.decls {
                                println!("// dcl ty {} reg {} usage {} index {} tex {} mask {:x}", dc.ty, dc.reg, dc.usage, dc.index, dc.tex, dc.mask);
                            }
                            let (body, iface) = dhcook::sm3::translate(&sh, "sm3_")?;
                            println!("{}", dhcook::sm3::standalone_module(&sh, &body, &iface));
                            return Ok(());
                        }
                        _ => {}
                    }
                }
            }
        }
        Some("smcolors") => {
            // dhtool smcolors <pkg> [mesh part]: static mesh components whose LOD 0 carries
            // painted vertex colours (`OverrideVertexColors`, after the light map), with the
            // light map's type and the colours' count
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let part = args.get(3).map(|s| s.to_ascii_lowercase());
            let (mut total, mut painted) = (0, 0);
            let mut types = std::collections::BTreeMap::<u32, u32>::new();
            for i in 0..pkg.exports.len() {
                let idx = i as i32 + 1;
                if pkg.class_name(idx) != "StaticMeshComponent" {
                    continue;
                }
                let Ok(od) = upk::read_object(&pkg, idx) else { continue };
                let mesh = match od.props.get("StaticMesh") {
                    Some(upk::Value::Object(o)) if *o != 0 => pkg.obj_path(*o),
                    _ => String::new(),
                };
                if part.as_ref().is_some_and(|p| !mesh.to_ascii_lowercase().contains(p)) {
                    continue;
                }
                let mut r = od.reader;
                let probe = (|| -> anyhow::Result<(u32, u8, u32, u32, Vec<u8>)> {
                    let nlod = r.count(8)?;
                    if nlod == 0 {
                        return Ok((99, 0, 0, 0, Vec::new()));
                    }
                    let n = r.count(4)?;
                    r.skip(n * 4)?;
                    let n = r.count(4)?;
                    r.skip(n * 4)?;
                    let ty = r.u32()?;
                    match ty {
                        0 => {}
                        1 => {
                            // FLightMap1D: guids, owner, directional samples (bulk), three
                            // scale vectors, simple samples (bulk)
                            let n = r.count(16)?;
                            r.skip(n * 16)?;
                            r.skip(4)?;
                            for k in 0..2 {
                                let _flags = r.u32()?;
                                let _count = r.u32()?;
                                let size = r.u32()?;
                                let _off = r.u32()?;
                                r.skip(size as usize)?;
                                if k == 0 {
                                    r.skip(3 * 12)?;
                                }
                            }
                        }
                        2 => {
                            let n = r.count(16)?;
                            r.skip(n * 16)?;
                            r.skip(3 * 16 + 16)?;
                        }
                        _ => return Ok((ty, 0, 0, 0, Vec::new())),
                    }
                    let has = r.u8()?;
                    if has == 0 {
                        return Ok((ty, 0, 0, 0, Vec::new()));
                    }
                    let stride = r.u32()?;
                    let num = r.u32()?;
                    let mut sample = Vec::new();
                    if num > 0 {
                        let es = r.u32()?;
                        let cnt = r.u32()?;
                        let data = r.bytes((es * cnt) as usize)?;
                        sample = data[..data.len().min(32)].to_vec();
                    }
                    Ok((ty, has, stride, num, sample))
                })();
                total += 1;
                if let Ok((ty, ..)) = &probe {
                    *types.entry(*ty).or_default() += 1;
                }
                match probe {
                    Ok((ty, has, stride, num, sample)) if has != 0 => {
                        painted += 1;
                        println!("{idx} {} lm {ty} colours stride {stride} n {num} {:02x?}", mesh, sample);
                    }
                    Ok((ty, has, ..)) => {
                        if part.is_some() {
                            println!("{idx} {mesh} lm {ty} colours flag {has}, {} bytes left", r.remaining());
                        }
                    }
                    Err(err) => println!("{idx} {} probe failed: {err}", mesh),
                }
            }
            println!("{painted} of {total} components painted; light map types {types:?}");
        }
        Some("particlevf") => {
            // dhtool particlevf: shader maps whose particle base pass pixel shader reads the
            // particle's colour (TEXCOORD1) while the local vertex factory's reads no colour: the
            // materials whose particle colour and alpha are lost drawn with the local programs
            let lib = dhcook::shadercache::CookedLibrary::read(&std::path::Path::new("cache").join("shaders.bin"))?;
            let ps = |list: &Vec<(String, [u8; 16])>| -> Option<dhcook::sm3::Shader> {
                let (_, g) = list.iter().find(|(ty, _)| ty == "TBasePassPixelShaderFNoLightMapPolicyNoSkyLightFALSEFALSE")?;
                dhcook::sm3::parse(lib.code.get(g)?).ok()
            };
            let (mut total, mut lost) = (0, 0);
            for (i, m) in lib.maps.iter().enumerate() {
                let find = |part: &str| m.mesh_maps.iter().find(|(vf, _)| vf == part).and_then(|(_, l)| ps(l));
                let Some(local) = find("FLocalVertexFactory") else { continue };
                let Some(part) = find("FParticleSubUVVertexFactory").or_else(|| find("FParticleVertexFactory")) else { continue };
                total += 1;
                let reads = |sh: &dhcook::sm3::Shader, usage: u32, index: u32| sh.decls.iter().any(|d| d.ty == 1 && d.usage == usage && d.index == index);
                if reads(&part, 5, 1) && !reads(&local, 10, 1) && !reads(&local, 10, 0) {
                    lost += 1;
                    println!("{i} {}", m.name);
                }
            }
            println!("{lost} of {total} particle-capable maps lose the particle colour in the local programs");
        }
        Some("findguid") => {
            // dhtool findguid <pkg> <32 hex digits as printed by the cooker>: exports containing it
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let h = &args[3];
            let mut needle = Vec::new();
            for k in 0..4 {
                let v = u32::from_str_radix(&h[k * 8..k * 8 + 8], 16)?;
                needle.extend_from_slice(&v.to_le_bytes());
            }
            for i in 1..=pkg.exports.len() as i32 {
                let e = &pkg.exports[i as usize - 1];
                let d = &pkg.data[e.offset..(e.offset + e.size).min(pkg.data.len())];
                if d.windows(16).any(|w| w == needle.as_slice()) {
                    println!("{i} [{}] {}", pkg.class_name(i), pkg.obj_path(i));
                }
            }
        }
        Some("refs") => {
            // dhtool refs <pkg> <export path or index>: objects whose properties reference it
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let target: i32 = match args[3].parse() { Ok(i) => i, Err(_) => pkg.find_export(&args[3]).expect("no such export") };
            fn scan(pkg: &upk::Package, props: &upk::Props, target: i32, path: &str, out: &mut Vec<String>) {
                for p in &props.0 {
                    match &p.value {
                        upk::Value::Object(o) if *o == target => out.push(format!("{path}.{}", p.name)),
                        upk::Value::Struct(_, sub) => scan(pkg, &upk::Props(sub.clone()), target, &format!("{path}.{}", p.name), out),
                        upk::Value::Array { offset, size, .. } => {
                            let d = &pkg.data[*offset..*offset + *size];
                            if d.chunks(4).any(|c| c.len() == 4 && i32::from_le_bytes([c[0], c[1], c[2], c[3]]) == target) {
                                out.push(format!("{path}.{}[?]", p.name));
                            }
                        }
                        _ => {}
                    }
                }
            }
            for i in 1..=pkg.exports.len() as i32 {
                let Ok(od) = upk::read_object(&pkg, i) else { continue };
                let mut out = Vec::new();
                scan(&pkg, &od.props, target, "", &mut out);
                if !out.is_empty() {
                    println!("{i} [{}] {} {:?}", pkg.class_name(i), pkg.obj_path(i), out);
                }
            }
        }
        Some("patch-post") => {
            // dhtool patch-post <dir> [map...]: a cooked map's level grade (`post`) taken again
            // from its persistent level's `WorldInfo.m_ArkDefaultPpSettings` found under <dir>
            // (as patch-dialogs finds packages), by the cook's rules now
            init_classes();
            let found = package_index(&PathBuf::from(&args[2]))?;
            let root = PathBuf::from("cache").join("maps");
            for m in cooked_maps(&root, &args[3..])? {
                let path = root.join(format!("{m}.json"));
                let mut scene: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                let Some(first) = scene["packages"].get(0).and_then(|v| v.as_str()).map(str::to_string) else { continue };
                let Some(p) = found.get(&first.to_ascii_lowercase()) else { println!("{m}: {first} not found"); continue };
                let pkg = upk::Package::from_bytes(first.clone(), p.clone(), std::fs::read(p)?)?;
                let Some(wi) = pkg.exports_of_class("WorldInfo").next() else { println!("{m}: no WorldInfo"); continue };
                let od = upk::read_object(&pkg, wi)?;
                let Some(upk::Value::Struct(_, pp)) = od.props.get("m_ArkDefaultPpSettings") else { println!("{m}: no settings of its own"); continue };
                let new = serde_json::to_value(dhcook::post_process(&upk::Props(pp.clone())))?;
                let old = scene["post"].clone();
                let changed: Vec<String> = new
                    .as_object()
                    .map(|o| o.iter().filter(|(k, v)| *k != "flags_read" && old.get(k.as_str()) != Some(v)).map(|(k, v)| format!("{k} {} -> {v}", old.get(k.as_str()).cloned().unwrap_or_default())).collect())
                    .unwrap_or_default();
                println!("{m}: {}", if changed.is_empty() { "as cooked".to_string() } else { changed.join(", ") });
                if old != new {
                    scene["post"] = new;
                    let tmp = path.with_extension("json.tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&scene)?)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        Some("patch-objectives") => {
            // dhtool patch-objectives <dir> [map...]: a cooked map's objectives given the states
            // their tasks start in and whether their tasks complete them, from their packages
            // under <dir> (each objective whose tasks are the cooked ones)
            let found = package_index(&PathBuf::from(&args[2]))?;
            let root = PathBuf::from("cache").join("maps");
            for m in cooked_maps(&root, &args[3..])? {
                let path = root.join(format!("{m}.json"));
                let mut scene: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                let names: Vec<String> = scene["packages"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let levels: Vec<std::sync::Arc<upk::Package>> = names
                    .iter()
                    .filter_map(|n| found.get(&n.to_ascii_lowercase()).and_then(|p| std::fs::read(p).ok().and_then(|b| upk::Package::from_bytes(n.clone(), p.clone(), b).ok())))
                    .map(std::sync::Arc::new)
                    .collect();
                let fresh = dhcook::kismet::objectives_of(&levels);
                let Some(objs) = scene["kismet"]["objectives"].as_array_mut() else { continue };
                let (mut changed, mut differ, mut missing) = (0, 0, 0);
                for o in objs.iter_mut() {
                    let Some(f) = o["path"].as_str().and_then(|p| fresh.iter().find(|f| f.path == p)) else {
                        missing += 1;
                        continue;
                    };
                    let tasks: Vec<&str> = o["tasks"].as_array().map(|a| a.iter().filter_map(|t| t["path"].as_str()).collect()).unwrap_or_default();
                    if tasks != f.tasks.iter().map(|t| t.path.as_str()).collect::<Vec<_>>() {
                        differ += 1;
                        continue;
                    }
                    let new = serde_json::to_value(f)?;
                    let mut keep = o.clone();
                    // (its texts as cooked; the states and the completing taken)
                    for (k, t) in keep["tasks"].as_array_mut().into_iter().flatten().zip(&f.tasks) {
                        match &t.initial {
                            Some(s) => k["initial"] = serde_json::json!(s),
                            None => {
                                k.as_object_mut().map(|m| m.remove("initial"));
                            }
                        }
                    }
                    match new.get("manual") {
                        Some(v) => keep["manual"] = v.clone(),
                        None => {
                            keep.as_object_mut().map(|m| m.remove("manual"));
                        }
                    }
                    if keep != *o {
                        *o = keep;
                        changed += 1;
                    }
                }
                println!("{m}: {changed} objectives given their tasks' states, {differ} differ, {missing} not found");
                if changed > 0 {
                    let tmp = path.with_extension("json.tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&scene)?)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        Some("patch-gamedata") => {
            // dhtool patch-gamedata <dir>: the cooked game data given what the statistics count
            // as civilians (`Twk_PlayerStats.m_CivilianNPCInfo`), from Startup under <dir>
            init_classes();
            let found = package_index(&PathBuf::from(&args[2]))?;
            let p = found.get("startup").ok_or_else(|| anyhow::anyhow!("no Startup under {}", args[2]))?;
            let startup = upk::Package::from_bytes("Startup".into(), p.clone(), std::fs::read(p)?)?;
            let set = dhcook::gamedata::civilian_npcs(&startup);
            println!("civilians: {:?} less {:?}", set.tweaks, set.excluded);
            let path = PathBuf::from("cache").join("game").join("gamedata.json");
            let mut d: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
            let v = serde_json::to_value(&set)?;
            if d["civilian_npcs"] != v {
                d["civilian_npcs"] = v;
                let tmp = path.with_extension("json.tmp");
                std::fs::write(&tmp, serde_json::to_vec(&d)?)?;
                std::fs::rename(&tmp, &path)?;
            }
        }
        Some("patch-locks") => {
            // dhtool patch-locks <dir> [map...]: a cooked map's scripted usable objects given the
            // lock they start with and its keys (their own `m_bLocked`, `m_MatchingKeys`), from
            // their packages under <dir>
            init_classes();
            let found = package_index(&PathBuf::from(&args[2]))?;
            let root = PathBuf::from("cache").join("maps");
            for m in cooked_maps(&root, &args[3..])? {
                let path = root.join(format!("{m}.json"));
                let mut scene: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                let names: Vec<String> = scene["packages"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                // (each locked one: its name, place, lock)
                let mut locks: Vec<(String, [f32; 3], dhcook::format::ActorLock)> = Vec::new();
                for n in &names {
                    let Some(p) = found.get(&n.to_ascii_lowercase()) else { continue };
                    let Ok(pkg) = std::fs::read(p).map_err(anyhow::Error::from).and_then(|b| upk::Package::from_bytes(n.clone(), p.clone(), b)) else { continue };
                    for i in 1..=pkg.exports.len() as i32 {
                        if pkg.class_name(i) != "DishonoredUsableObject" || !pkg.obj_path(i).starts_with("TheWorld.PersistentLevel.") {
                            continue;
                        }
                        let Ok(od) = upk::read_object(&pkg, i) else { continue };
                        if od.props.bool("m_bLocked") != Some(true) {
                            continue;
                        }
                        let keys = match od.props.get("m_MatchingKeys") {
                            Some(upk::Value::Array { count, offset, .. }) => {
                                let mut r = upk::Reader::at(&pkg.data, *offset);
                                (0..*count).filter_map(|_| r.fstring().ok()).filter(|s| !s.is_empty()).collect()
                            }
                            _ => Vec::new(),
                        };
                        // (its tweak's sounds and words, where the tweak is the package's own)
                        let mut lock = dhcook::format::ActorLock { keys, ..Default::default() };
                        if let Some(tp) = od.props.object("m_pUsableObjTweaks").filter(|o| *o > 0).and_then(|o| upk::read_object(&pkg, o).ok()) {
                            let sound = |k: &str| tp.props.object(k).filter(|o| *o != 0).map(|o| pkg.obj_name(o).to_string()).unwrap_or_default();
                            lock.unlock_sound = sound("m_pUnlockSoundEvent");
                            lock.locked_sound = sound("m_pUseWhileLockedSoundEvent");
                            lock.message = match tp.props.get("m_LockedMessage") {
                                Some(upk::Value::Str(s)) | Some(upk::Value::Name(s)) => s.clone(),
                                _ => String::new(),
                            };
                        }
                        locks.push((pkg.obj_name(i).to_string(), od.props.vector("Location").unwrap_or([0.0; 3]), lock));
                    }
                }
                let Some(actors) = scene["kismet"]["actors"].as_array_mut() else { continue };
                let mut set = 0;
                for a in actors.iter_mut() {
                    if a["class"].as_str() != Some("DishonoredUsableObject") {
                        continue;
                    }
                    let at: Vec<f32> = a["ue_location"].as_array().map(|v| v.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect()).unwrap_or_default();
                    let d = |p: &[f32; 3]| at.iter().zip(p).map(|(a, b)| (a - b) * (a - b)).sum::<f32>();
                    let near = locks.iter().filter(|l| a["name"].as_str() == Some(l.0.as_str())).min_by(|x, y| d(&x.1).total_cmp(&d(&y.1)));
                    if let Some((_, _, lock)) = near.filter(|l| d(&l.1) < 100.0) {
                        let v = serde_json::to_value(lock)?;
                        if a["lock"] != v {
                            a["lock"] = v;
                            set += 1;
                        }
                    }
                }
                println!("{m}: {} locked usables in its packages, {set} of its scripts' given their lock", locks.len());
                if set > 0 {
                    let tmp = path.with_extension("json.tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&scene)?)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        Some("patch-pitch") => {
            // dhtool patch-pitch <dir> [map...]: the cooked maps' player clips given where their view
            // is to be brought (`DishonoredNotify_CameraPitchTarget`), from Startup under <dir>
            init_classes();
            let found = package_index(&PathBuf::from(&args[2]))?;
            let p = found.get("startup").ok_or_else(|| anyhow::anyhow!("no Startup package"))?;
            let pkg = upk::Package::from_bytes("Startup".into(), p.clone(), std::fs::read(p)?)?;
            // (each one: its set, its clip, when, the start and the target)
            let mut marks: Vec<(String, String, (f32, f32, f32))> = Vec::new();
            for i in 1..=pkg.exports.len() as i32 {
                if pkg.class_name(i) != "DishonoredNotify_CameraPitchTarget" {
                    continue;
                }
                let seq = pkg.exports[i as usize - 1].outer;
                let (Ok(np), Ok(sp)) = (upk::read_object(&pkg, i), upk::read_object(&pkg, seq)) else { continue };
                let Some((c, o, sz)) = sp.props.array("Notifies") else { continue };
                let at = upk::props::parse_struct_array(&pkg, o, sz, c).unwrap_or_default().iter().find(|n| n.object("Notify") == Some(i)).and_then(|n| n.float("Time"));
                let (Some(at), Some(clip)) = (at, sp.props.name("SequenceName")) else { continue };
                let v = |k: &str| np.props.float(k).unwrap_or(0.0);
                let set = pkg.obj_path(seq).rsplit_once('.').map(|x| x.0.to_string()).unwrap_or_default();
                marks.push((set, clip.to_string(), (at, v("m_fCamera_StartPitch"), v("m_fCamera_TargetPitch"))));
            }
            println!("{} clips: {marks:?}", marks.len());
            let root = PathBuf::from("cache").join("maps");
            for m in cooked_maps(&root, &args[3..])? {
                let path = root.join(format!("{m}.json"));
                let mut scene: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                let Some(all) = scene["clip_marks"].as_array_mut() else { continue };
                let mut set = 0;
                for (s, clip, at) in &marks {
                    // (only the sets the map has)
                    if !all.iter().any(|c| c["set"] == s.as_str()) {
                        continue;
                    }
                    let v = serde_json::to_value(at)?;
                    match all.iter_mut().find(|c| c["set"] == s.as_str() && c["clip"] == clip.as_str()) {
                        Some(c) if c["pitch"] == v => {}
                        Some(c) => {
                            c["pitch"] = v;
                            set += 1;
                        }
                        None => {
                            all.push(serde_json::to_value(dhcook::format::ClipMarks { set: s.clone(), clip: clip.clone(), pitch: Some(*at), ..Default::default() })?);
                            set += 1;
                        }
                    }
                }
                println!("{m}: {set} clips given their pitch");
                if set > 0 {
                    let tmp = path.with_extension("json.tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&scene)?)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        Some("patch-matinees") => {
            // dhtool patch-matinees <dir> [map...]: the cooked maps' scenes given the tracks the
            // cook once passed by (the player's look, the AI's control, materials, colours, sound
            // parameters, slow motion, moves split by axis, their animations' weights), from their level
            // packages under
            // <dir>: each scene that is the one the cook took from them before
            init_classes();
            let found = package_index(&PathBuf::from(&args[2]))?;
            let root = PathBuf::from("cache").join("maps");
            for m in cooked_maps(&root, &args[3..])? {
                let path = root.join(format!("{m}.json"));
                let mut scene: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                let names: Vec<String> = scene["packages"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let levels: Vec<std::sync::Arc<upk::Package>> = names
                    .iter()
                    .filter_map(|n| found.get(&n.to_ascii_lowercase()).and_then(|p| std::fs::read(p).ok().and_then(|b| upk::Package::from_bytes(n.clone(), p.clone(), b).ok())))
                    .map(std::sync::Arc::new)
                    .collect();
                // (through the same types, so their numbers compare alike)
                let mut fresh: std::collections::HashMap<String, serde_json::Value> = Default::default();
                for (old, new) in dhcook::kismet::matinees_of(&levels) {
                    // (one given them already is itself; one without its animations' root motion,
                    // or their weights either, as those cooked before them)
                    let bare = |m: &dhcook::format::KMatinee, weights: bool| {
                        let mut m = m.clone();
                        for g in &mut m.groups {
                            g.tracks.retain(|t| !matches!(t, dhcook::format::KTrack::AnimRoot(_)) && (weights || !matches!(t, dhcook::format::KTrack::AnimWeight(_))));
                        }
                        serde_json::to_string(&m)
                    };
                    let (given, some, had, old) = (serde_json::to_string(&new)?, bare(&new, true)?, bare(&new, false)?, bare(&old, false)?);
                    let new = serde_json::to_value(&new)?;
                    for k in [given, some, had, old] {
                        fresh.entry(k).or_insert(new.clone());
                    }
                }
                let Some(all) = scene["kismet"]["matinees"].as_array_mut() else { continue };
                let (mut given, mut same, mut unlike) = (0, 0, 0);
                for x in all.iter_mut() {
                    let Ok(old) = serde_json::from_value::<dhcook::format::KMatinee>(x.clone()) else { continue };
                    match fresh.get(&serde_json::to_string(&old)?) {
                        Some(new) if serde_json::to_string(new)? == serde_json::to_string(&serde_json::to_value(&old)?)? => same += 1,
                        Some(new) => {
                            *x = new.clone();
                            given += 1;
                        }
                        None => unlike += 1,
                    }
                }
                println!("{m}: {given} scenes given their tracks, {same} have none to give, {unlike} not found so ({} in the packages)", fresh.len());
                if given > 0 {
                    let tmp = path.with_extension("json.tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&scene)?)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        Some("patch-ops") => {
            // dhtool patch-ops <dir> [map...]: the cooked maps' script ops given the colours they
            // set (`SeqAct_CameraFade`'s `FadeColor`) and what the pickups a variable names hold
            // (`DisSeqAct_GivePickup`), from their level packages under <dir>
            init_classes();
            let found = package_index(&PathBuf::from(&args[2]))?;
            let root = PathBuf::from("cache").join("maps");
            for m in cooked_maps(&root, &args[3..])? {
                let path = root.join(format!("{m}.json"));
                let mut scene: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                let names: Vec<String> = scene["packages"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let levels: Vec<std::sync::Arc<upk::Package>> = names
                    .iter()
                    .filter_map(|n| found.get(&n.to_ascii_lowercase()).and_then(|p| std::fs::read(p).ok().and_then(|b| upk::Package::from_bytes(n.clone(), p.clone(), b).ok())))
                    .map(std::sync::Arc::new)
                    .collect();
                let kismet: dhcook::format::Kismet = serde_json::from_value(scene["kismet"].clone())?;
                let fresh = dhcook::kismet::op_colors_of(&levels);
                let Some(ops) = scene["kismet"]["ops"].as_array_mut() else { continue };
                // (the same ops in the same order, but for those the cook added)
                let mut at = Vec::new();
                for (i, o) in ops.iter().enumerate() {
                    if fresh.get(at.len()).is_some_and(|f| o["class"].as_str() == Some(f.0.as_str()) && o["name"].as_str() == Some(f.1.as_str())) {
                        at.push(i);
                    }
                }
                if at.len() != fresh.len() {
                    println!("{m}: its {} ops aren't its packages' {} ({} the same)", ops.len(), fresh.len(), at.len());
                    continue;
                }
                let mut given = 0;
                for (i, (_, _, colors)) in at.into_iter().zip(&fresh) {
                    let o = &mut ops[i];
                    for (k, v) in colors {
                        o["props"][k] = serde_json::to_value(v)?;
                        given += 1;
                    }
                }
                let mut pickups = 0;
                for (i, o) in kismet.ops.iter().enumerate().filter(|(_, o)| o.class == "DisSeqAct_GivePickup" && !o.props.contains_key("m_pPickup")) {
                    let Some(path) = kismet.given_pickup(i) else { continue };
                    let gives = dhcook::pickup_given(&levels, &path);
                    println!("    {} gives {path}: {gives:?}", o.name);
                    ops[i]["props"]["m_pPickup"] = serde_json::json!({ "Str": path });
                    for (k, v) in gives {
                        ops[i]["props"][k] = serde_json::to_value(v)?;
                        pickups += 1;
                    }
                }
                println!("{m}: {given} colours, {pickups} pickups");
                if given + pickups > 0 {
                    let tmp = path.with_extension("json.tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&scene)?)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        Some("patch-effects") => {
            // dhtool patch-effects <dir> [map...]: the cooked maps given the gameplay effects they
            // haven't (`GAME_EFFECTS`), from their level packages under <dir>, where they have the
            // effects' materials and meshes
            let dir = PathBuf::from(&args[2]);
            let found = package_index(&dir)?;
            let root = PathBuf::from("cache").join("maps");
            for m in cooked_maps(&root, &args[3..])? {
                let path = root.join(format!("{m}.json"));
                let bytes = std::fs::read(&path)?;
                let mut raw: serde_json::Value = serde_json::from_slice(&bytes)?;
                let scene: dhcook::format::Scene = serde_json::from_slice(&bytes)?;
                let had = scene.particle_systems.len();
                let assets = dhcook::resolver::Assets::of(found.clone(), &dir);
                let (scene, added, wanting) = dhcook::add_effects(&assets, scene);
                println!("{m}: {} added {added:?}{}", added.len(), if wanting.is_empty() { String::new() } else { format!("; wanting {wanting:?}") });
                if added.is_empty() {
                    continue;
                }
                let systems = raw["particle_systems"].as_array_mut().ok_or_else(|| anyhow::anyhow!("no particle systems"))?;
                for s in &scene.particle_systems[had..] {
                    systems.push(serde_json::to_value(s)?);
                }
                raw["effects"] = serde_json::to_value(&scene.effects)?;
                let tmp = path.with_extension("json.tmp");
                std::fs::write(&tmp, serde_json::to_vec(&raw)?)?;
                std::fs::rename(&tmp, &path)?;
            }
        }
        Some("patch-npcs") => {
            // dhtool patch-npcs <dir> [map...]: the cooked maps' characters given their part in the
            // story (`m_pPlotSettingsTweak`: whose death, anger or possession ends the game), the
            // maps their squads' caps (`m_SquadInfos`) and the spawners the time between two they
            // make and whether their bodies are only out cold, from the packages under <dir>
            init_classes();
            let found = package_index(&PathBuf::from(&args[2]))?;
            let root = PathBuf::from("cache").join("maps");
            for m in cooked_maps(&root, &args[3..])? {
                let path = root.join(format!("{m}.json"));
                let mut scene: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                let names: Vec<String> = scene["packages"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let levels: Vec<upk::Package> = names.iter().filter_map(|n| found.get(&n.to_ascii_lowercase()).and_then(|p| std::fs::read(p).ok().and_then(|b| upk::Package::from_bytes(n.clone(), p.clone(), b).ok()))).collect();
                let (mut given, mut lost) = (Vec::new(), 0);
                for ty in scene["npc_types"].as_array_mut().into_iter().flatten() {
                    let Some(name) = ty["name"].as_str().map(str::to_string) else { continue };
                    match dhcook::plot_settings_of(&levels, &name) {
                        Ok(Some(p)) => {
                            let end = |o: &Option<(f32, String)>| o.as_ref().map(|o| format!("{} s \"{}\"", o.0, o.1)).unwrap_or_default();
                            given.push(format!("{} dead [{}] hostile [{}] possessed [{}] {:?}", name.rsplit('.').next().unwrap_or(""), end(&p.dead), end(&p.hostile), end(&p.possessed), p.damage));
                            ty["plot"] = serde_json::to_value(&p)?;
                        }
                        Ok(None) => {
                            ty.as_object_mut().map(|o| o.remove("plot"));
                        }
                        Err(()) => lost += 1,
                    }
                }
                println!("{m}: {} characters of the story's, {lost} tweaks not found", given.len());
                for g in &given {
                    println!("    {g}");
                }
                // (each spawner: its name, place, delay, whether knocked out)
                let mut makes: Vec<(String, [f32; 3], f32, bool)> = Vec::new();
                for pkg in &levels {
                    for i in (1..=pkg.exports.len() as i32).filter(|&i| pkg.class_name(i).ends_with("Spawner")) {
                        let Ok(od) = upk::read_object(pkg, i) else { continue };
                        let delay = if od.props.bool("m_bOverrideDelayBetweenSpawns") == Some(true) { od.props.float("m_fDelayBetweenSpawnsOverride").unwrap_or(0.0) } else { 0.0 };
                        let out = od.props.bool("m_bTreatAsKnockedOut") == Some(true);
                        if delay > 0.0 || out {
                            makes.push((pkg.obj_name(i).to_string(), od.props.vector("Location").unwrap_or([0.0; 3]), delay, out));
                        }
                    }
                }
                let mut set = 0;
                for sp in scene["spawners"].as_array_mut().into_iter().flatten() {
                    let at = |i: usize| sp["position"][i].as_f64().unwrap_or(0.0) as f32;
                    let here = [at(0), at(1), at(2)];
                    // (UE's place in Bevy's axes)
                    let near = |l: &[f32; 3]| {
                        let p = dhcook::xform::ue_point(*l);
                        (0..3).map(|i| (p[i] - here[i]).abs()).fold(0.0, f32::max) < 0.05
                    };
                    let Some(m) = makes.iter().find(|m| sp["name"].as_str() == Some(m.0.as_str()) && near(&m.1)) else { continue };
                    sp["delay"] = serde_json::json!(m.2);
                    sp["knocked_out"] = serde_json::json!(m.3);
                    set += 1;
                }
                if set > 0 {
                    println!("    {set} of {} spawners given their delay or their bodies' state", makes.len());
                }
                // (its persistent level's, the first of its packages)
                let squads = levels.first().map(dhcook::squad_caps).unwrap_or_default();
                let n = |s: &str| scene["spawners"].as_array().map_or(0, |a| a.iter().filter(|x| x["squad"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(s))).count());
                for (s, alive, total) in squads.iter().filter(|(s, a, t)| n(s) > *a as usize || n(s) > *t as usize) {
                    println!("    squad {s}: {} spawners, {alive} at once, {total} in all", n(s));
                }
                scene["squads"] = serde_json::to_value(&squads)?;
                if !given.is_empty() || !squads.is_empty() || set > 0 {
                    let tmp = path.with_extension("json.tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&scene)?)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        Some("patch-anims") => {
            // dhtool patch-anims <dir> [map...]: the cooked maps' animations brought up to the cook's
            // from the packages under <dir>: those with fewer joints than their set has tracks (the
            // guards' postures, Corvo's bare-handed walk) put on the bones they were made for, each
            // given its root bone's path and its sounds' volumes and pitches
            init_classes();
            let found = package_index(&PathBuf::from(&args[2]))?;
            let root = PathBuf::from("cache").join("maps");
            let mut done: std::collections::HashSet<String> = Default::default();
            // (those of the packages every map has, sought in all of them after: the set, its
            // mesh's root bone and transform)
            type Sought = (String, String, Option<(glam::Quat, glam::Vec3)>);
            let mut elsewhere: std::collections::BTreeMap<String, Sought> = Default::default();
            // (each body mesh's transform, once found)
            let mut xforms: std::collections::HashMap<String, (glam::Quat, glam::Vec3)> = Default::default();
            let export = |p: &upk::Package, name: &str, class: &str| p.find_export(name).filter(|e| p.exports[*e as usize - 1].size > 0 && p.class_name(*e) == class);
            for m in cooked_maps(&root, &args[3..])? {
                let scene: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join(format!("{m}.json")))?)?;
                let names: Vec<String> = scene["packages"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let levels: Vec<upk::Package> = names.iter().filter_map(|n| found.get(&n.to_ascii_lowercase()).and_then(|p| std::fs::read(p).ok().and_then(|b| upk::Package::from_bytes(n.clone(), p.clone(), b).ok()))).collect();
                let (Some(sets), Some(types), Some(skeletons)) = (scene["anim_sets"].as_array(), scene["npc_types"].as_array(), scene["skeletons"].as_array()) else { continue };
                let (mut files, mut clips, mut roots, mut lost) = (0, 0, 0, 0);
                for (i, s) in sets.iter().enumerate() {
                    let (Some(name), Some(file)) = (s["name"].as_str(), s["file"].as_str()) else { continue };
                    if done.contains(file) {
                        continue;
                    }
                    let Some(ty) = types.iter().find(|t| t["anim_sets"].as_array().is_some_and(|a| a.iter().any(|x| x.as_u64() == Some(i as u64)))) else { continue };
                    let Some(bone) = ty["skeleton"].as_u64().and_then(|k| skeletons.get(k as usize)).and_then(|k| k["bones"][0]["name"].as_str()) else { continue };
                    let mesh = ty["body"].as_u64().and_then(|b| scene["meshes"][b as usize]["name"].as_str()).unwrap_or_default().to_string();
                    if !xforms.contains_key(&mesh) {
                        if let Some(x) = levels.iter().find_map(|p| export(p, &mesh, "SkeletalMesh").and_then(|e| dhcook::mesh_xform(p, e))) {
                            xforms.insert(mesh.clone(), x);
                        }
                    }
                    let x = xforms.get(&mesh).copied();
                    let set = levels.iter().find_map(|p| export(p, name, "AnimSet").map(|e| (p, e)));
                    let (Some((pkg, set)), Some(_)) = (set, x) else {
                        lost += 1;
                        elsewhere.entry(file.to_string()).or_insert((name.to_string(), bone.to_string(), x));
                        continue;
                    };
                    done.insert(file.to_string());
                    let (n, r) = dhcook::refit_anim_set(pkg, set, bone, x, &PathBuf::from("cache").join(file))?;
                    files += 1;
                    clips += n;
                    roots += r;
                }
                println!("{m}: {files} sets, {clips} animations put on their bones, {roots} roots that move ({lost} sets or meshes not in its packages)");
            }
            elsewhere.retain(|f, _| !done.contains(f));
            // (their meshes' transforms, for those still lacking them)
            for p in found.values() {
                if elsewhere.is_empty() {
                    break;
                }
                let Ok(pkg) = std::fs::read(p).map_err(anyhow::Error::from).and_then(|b| upk::Package::from_bytes(String::new(), p.clone(), b)) else { continue };
                let here: Vec<String> = elsewhere.iter().filter(|(_, (n, _, _))| export(&pkg, n, "AnimSet").is_some()).map(|(f, _)| f.clone()).collect();
                for file in here {
                    let Some((name, bone, x)) = elsewhere.remove(&file) else { continue };
                    let (n, r) = dhcook::refit_anim_set(&pkg, pkg.find_export(&name).unwrap_or(0), &bone, x, &PathBuf::from("cache").join(&file))?;
                    println!("{name}: {n} animations put on their bones, {r} roots that move{}", if x.is_none() { " (its mesh's transform not found)" } else { "" });
                }
            }
            for (file, (name, ..)) in &elsewhere {
                println!("{name} ({file}) not found");
            }
        }
        Some("patch-usables") => {
            // dhtool patch-usables <dir> [map...]: a cooked map's usable objects given their words
            // (their usable tweak's `m_pInteractableTweaks`: `m_Name`, `m_InteractText`; the
            // tweak's, else its fallbacks' found in the package), from their packages under <dir>
            init_classes();
            let found = package_index(&PathBuf::from(&args[2]))?;
            let root = PathBuf::from("cache").join("maps");
            for m in cooked_maps(&root, &args[3..])? {
                let path = root.join(format!("{m}.json"));
                let mut scene: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                let names: Vec<String> = scene["packages"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                // (each one: its name, place, words)
                let mut words: Vec<(String, [f32; 3], (String, String))> = Vec::new();
                for n in &names {
                    let Some(p) = found.get(&n.to_ascii_lowercase()) else { continue };
                    let Ok(pkg) = std::fs::read(p).map_err(anyhow::Error::from).and_then(|b| upk::Package::from_bytes(n.clone(), p.clone(), b)) else { continue };
                    let text = |props: &upk::props::Props, k: &str| match props.get(k) {
                        Some(upk::Value::Str(s)) | Some(upk::Value::Name(s)) => s.clone(),
                        _ => String::new(),
                    };
                    for i in 1..=pkg.exports.len() as i32 {
                        if !pkg.class_name(i).contains("UsableObject") || !pkg.obj_path(i).starts_with("TheWorld.PersistentLevel.") {
                            continue;
                        }
                        let Ok(od) = upk::read_object(&pkg, i) else { continue };
                        let Some(tp) = od.props.object("m_pUsableObjTweaks").filter(|o| *o > 0).and_then(|o| upk::read_object(&pkg, o).ok()) else { continue };
                        // the tweak, then its fallbacks ("pkg+++Group.Name Class")
                        let mut chain = vec![tp];
                        if let Some(upk::Value::Array { count, offset, size }) = chain[0].props.get("m_FallbackChainCooked") {
                            for f in upk::props::parse_struct_array(&pkg, *offset, *size, *count).unwrap_or_default() {
                                let fp = f.name("m_FallbackName").map(|n| n.split(' ').next().unwrap_or("").replace("+++", ".")).unwrap_or_default();
                                if let Some(o) = pkg.find_export(&fp).and_then(|o| upk::read_object(&pkg, o).ok()) {
                                    chain.push(o);
                                }
                            }
                        }
                        let Some(it) = chain.iter().find_map(|c| c.props.object("m_pInteractableTweaks").filter(|o| *o > 0)).and_then(|o| upk::read_object(&pkg, o).ok()) else { continue };
                        let w = (text(&it.props, "m_Name"), text(&it.props, "m_InteractText"));
                        if w.0.is_empty() && w.1.is_empty() {
                            continue;
                        }
                        words.push((pkg.obj_name(i).to_string(), od.props.vector("Location").unwrap_or([0.0; 3]), w));
                    }
                }
                let Some(actors) = scene["kismet"]["actors"].as_array_mut() else { continue };
                let mut set = 0;
                for a in actors.iter_mut() {
                    if !a["class"].as_str().is_some_and(|c| c.contains("UsableObject")) {
                        continue;
                    }
                    let at: Vec<f32> = a["ue_location"].as_array().map(|v| v.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect()).unwrap_or_default();
                    let d = |p: &[f32; 3]| at.iter().zip(p).map(|(a, b)| (a - b) * (a - b)).sum::<f32>();
                    let near = words.iter().filter(|l| a["name"].as_str() == Some(l.0.as_str())).min_by(|x, y| d(&x.1).total_cmp(&d(&y.1)));
                    if let Some((_, _, w)) = near.filter(|l| d(&l.1) < 100.0) {
                        let v = serde_json::to_value(w)?;
                        if a["interact"] != v {
                            a["interact"] = v;
                            set += 1;
                        }
                    }
                }
                println!("{m}: {} usables with words in its packages, {set} of its scripts' given them", words.len());
                if set > 0 {
                    let tmp = path.with_extension("json.tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&scene)?)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        Some("patch-music") => {
            // dhtool patch-music <dir> [map...]: a cooked map's characters given what a fight with
            // them adds to the music (their pawn tweak's `m_CombatIntensityType`), from their
            // packages under <dir>
            init_classes();
            let found = package_index(&PathBuf::from(&args[2]))?;
            let root = PathBuf::from("cache").join("maps");
            for m in cooked_maps(&root, &args[3..])? {
                let path = root.join(format!("{m}.json"));
                let mut scene: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                let names: Vec<String> = scene["packages"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let levels: Vec<upk::Package> = names.iter().filter_map(|n| found.get(&n.to_ascii_lowercase()).and_then(|p| std::fs::read(p).ok().and_then(|b| upk::Package::from_bytes(n.clone(), p.clone(), b).ok()))).collect();
                let Some(types) = scene["npc_types"].as_array_mut() else { continue };
                let (mut set, mut lost) = (0, 0);
                let mut kinds = std::collections::BTreeMap::new();
                for ty in types.iter_mut() {
                    let Some(name) = ty["name"].as_str().map(str::to_string) else { continue };
                    let props = levels.iter().find_map(|pkg| pkg.find_export(&name).filter(|i| pkg.exports[*i as usize - 1].size > 0).and_then(|i| upk::read_object(pkg, i).ok()));
                    let Some(od) = props else {
                        lost += 1;
                        continue;
                    };
                    let k = match od.props.get("m_CombatIntensityType") {
                        Some(upk::Value::Enum(e)) | Some(upk::Value::Name(e)) => dhcook::music_intensity_type(e),
                        _ => 0,
                    };
                    *kinds.entry(k).or_insert(0) += 1;
                    if ty["stats"].is_object() && ty["stats"]["music"] != serde_json::json!(k) {
                        ty["stats"]["music"] = serde_json::json!(k);
                        set += 1;
                    }
                }
                println!("{m}: {set} characters given their music, {lost} tweaks not found; by kind {kinds:?}");
                if set > 0 {
                    let tmp = path.with_extension("json.tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&scene)?)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        Some("patch-barks") => {
            // dhtool patch-barks <dir> [map...] [--force]: a cooked map's barks (its characters'
            // voices' hook graphs) taken again from the voices in its level packages under <dir>,
            // where the cook's are the same; with --force wherever they differ
            let found = package_index(&PathBuf::from(&args[2]))?;
            let root = PathBuf::from("cache").join("maps");
            let force = args.iter().any(|a| a == "--force");
            let named: Vec<String> = args[3..].iter().filter(|a| !a.starts_with("--")).cloned().collect();
            for m in cooked_maps(&root, &named)? {
                let path = root.join(format!("{m}.json"));
                let mut scene: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                let names: Vec<String> = scene["packages"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let levels: Vec<std::sync::Arc<upk::Package>> = names
                    .iter()
                    .filter_map(|n| found.get(&n.to_ascii_lowercase()).and_then(|p| std::fs::read(p).ok().and_then(|b| upk::Package::from_bytes(n.clone(), p.clone(), b).ok())))
                    .map(std::sync::Arc::new)
                    .collect();
                // (the level's own voices, and the spawners they are for)
                let given = dhcook::kismet::spawner_voices(&levels);
                let own: std::collections::HashSet<String> = given.iter().map(|(_, _, k, v)| levels[*k].obj_path(*v)).collect();
                let before_all = scene["barks"].clone();
                let Some(barks) = scene["barks"].as_array_mut() else { continue };
                let (mut renewed, mut same, mut differ, mut missing) = (0, 0, 0, 0);
                for b in barks.iter_mut() {
                    let Some(name) = b["name"].as_str().map(str::to_string) else { continue };
                    let voice = levels.iter().find_map(|pkg| {
                        (1..=pkg.exports.len() as i32).find(|&i| pkg.class_name(i).starts_with("DisDialogVoiceData") && pkg.obj_path(i) == name).and_then(|i| dhcook::kismet::bark_voice(pkg, i, own.contains(&name)))
                    });
                    let Some(v) = voice else {
                        missing += 1;
                        continue;
                    };
                    let new = serde_json::to_value(&v)?;
                    // (its own recordings, taken again below)
                    let old = serde_json::from_value::<dhcook::format::BarkVoice>(b.clone()).ok().map(|o| serde_json::to_value(dhcook::format::BarkVoice { own: Default::default(), ..o })).transpose()?;
                    // (the new as the cook had it before it knew the speaker's and Corvo's branches:
                    // those passed through)
                    let mut before = new.clone();
                    // (and before it knew a graph's outputs, conversations and ways to the next
                    // tree: passed through, a hook with none of its lines left out)
                    before.as_object_mut().map(|o| (o.remove("matched"), o.remove("own")));
                    if let Some(hooks) = before["hooks"].as_array_mut() {
                        hooks.retain(|h| h["lines"].as_array().is_some_and(|l| !l.is_empty()));
                    }
                    for h in before["hooks"].as_array_mut().into_iter().flatten() {
                        h.as_object_mut().map(|o| o.remove("near"));
                        for n in h["nodes"].as_array_mut().into_iter().flatten() {
                            let s = &n["step"];
                            let fired = s.get("Branch").is_some_and(|b| b.get("Fired").is_some());
                            if fired || s.get("Output").or(s.get("Conversation")).or(s.get("Darkness")).or(s.get("SetFlag")).is_some() || *s == serde_json::json!("Fallback") {
                                n["step"] = serde_json::json!("Pass");
                            }
                        }
                    }
                    // (nor how long a time limit is unset, nor whose it is)
                    for n in before["hooks"].as_array_mut().into_iter().flatten().flat_map(|h| h["nodes"].as_array_mut().into_iter().flatten()) {
                        let s = n["step"].get("TimeLimit").or(n["step"].get("TimeLimitOwn")).and_then(|s| s.as_f64());
                        if let Some(s) = s {
                            n["step"] = serde_json::json!({ "TimeLimit": if s == 30.0 { 0.0 } else { s } });
                        }
                    }
                    let knew = before.clone();
                    for h in before["hooks"].as_array_mut().into_iter().flatten() {
                        // (and before it knew what a distraction's outputs answer)
                        h.as_object_mut().map(|o| o.remove("links"));
                        for n in h["nodes"].as_array_mut().into_iter().flatten() {
                            let br = n["step"].get("Branch");
                            if br.is_some_and(|b| b.get("Seen").or(b.get("Equipped")).or(b.get("Tweaks")).or(b.get("HasItem")).or(b.get("Faction")).or(b.get("Spawner")).or(b.get("Relationship")).is_some() || *b == serde_json::json!("Available") || *b == serde_json::json!("CombatStatus")) {
                                n["step"] = serde_json::json!("Pass");
                            }
                        }
                    }
                    // (or as it had it once it knew those branches, all but the hooks' links)
                    let unlink = |v: &serde_json::Value| {
                        let mut v = v.clone();
                        for h in v["hooks"].as_array_mut().into_iter().flatten() {
                            h.as_object_mut().map(|o| o.remove("links"));
                        }
                        v
                    };
                    if old.as_ref() == Some(&new) {
                        same += 1;
                    } else if force || old.as_ref() == Some(&before) || old.as_ref() == Some(&knew) || old.as_ref().map(unlink) == Some(unlink(&new)) {
                        *b = new;
                        renewed += 1;
                    } else {
                        differ += 1;
                        if std::env::var("DH_PATCH_LOG").is_ok() {
                            // (where: the first hook that differs, and how)
                            let (o, b) = (old.as_ref().map(|o| o["hooks"].clone()).unwrap_or_default(), before["hooks"].clone());
                            let (oa, ba) = (o.as_array().cloned().unwrap_or_default(), b.as_array().cloned().unwrap_or_default());
                            let first = (0..oa.len().max(ba.len())).find(|&k| oa.get(k) != ba.get(k));
                            let show = |h: Option<&serde_json::Value>| h.map(|h| format!("{} lines {} nodes {}", h["hook"], h["lines"].as_array().map_or(0, |a| a.len()), h["nodes"].as_array().map_or(0, |a| a.len()))).unwrap_or_default();
                            println!("  {name}: {} hooks cooked, {} now; first differing {first:?}: {} | {}", oa.len(), ba.len(), first.map(|k| show(oa.get(k))).unwrap_or_default(), first.map(|k| show(ba.get(k))).unwrap_or_default());
                        }
                    }
                }
                // the spawners' own voices: each into the barks, once
                let mut voiced = 0;
                for (name, at, k, v) in &given {
                    let path = levels[*k].obj_path(*v);
                    let barks = scene["barks"].as_array_mut().unwrap();
                    let id = match barks.iter().position(|b| b["name"] == path.as_str()) {
                        Some(i) => i,
                        None => {
                            let Some(b) = dhcook::kismet::bark_voice(&levels[*k], *v, true) else { continue };
                            barks.push(serde_json::to_value(&b)?);
                            barks.len() - 1
                        }
                    };
                    let here = |s: &serde_json::Value| (0..3).all(|i| s["position"][i].as_f64().is_some_and(|x| (x as f32 - at[i]).abs() < 0.02));
                    for s in scene["spawners"].as_array_mut().into_iter().flatten().filter(|s| s["name"] == name.as_str() && here(s)) {
                        s["voice"] = id.into();
                        voiced += 1;
                    }
                }
                // and each voice's own recordings of the conversations' lines
                let trees: Vec<dhcook::format::KDialogTree> = serde_json::from_value(scene["kismet"]["dialog_trees"].clone()).unwrap_or_default();
                if let Ok(mut all) = serde_json::from_value::<Vec<dhcook::format::BarkVoice>>(scene["barks"].clone()) {
                    dhcook::kismet::own_recordings(&levels, &trees, &mut all);
                    scene["barks"] = serde_json::to_value(&all)?;
                }
                let own_lines: usize = scene["barks"].as_array().map_or(0, |a| a.iter().map(|b| b["own"].as_object().map_or(0, |o| o.len())).sum());
                println!("{m}: {same} as cooked, {renewed} renewed, {differ} differ, {missing} not found; {voiced} of {} spawners given their level's voice, {own_lines} lines in the voices' own recordings", given.len());
                if voiced > 0 || scene["barks"] != before_all {
                    let tmp = path.with_extension("json.tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&scene)?)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        Some("patch-dialogs") => {
            // dhtool patch-dialogs <dir> [map...]: a cooked map's conversations brought up to the
            // cook's, from the level packages found under <dir> (`<name>.upk`, or a TFC
            // Installer's `<name>.upkBackup`, the first found by sorted path): each
            // conversation whose steps are the cooked ones but for the ways that now go on as
            // another (`Goto` where an `End` was) takes them, and conversations they go on as
            // that weren't cooked are added. Nothing else of the map changes. With --force, every
            // conversation of a tree found takes the cook's steps (once a map is known to have
            // been cooked from the same packages: none differing but for its ends).
            let found = package_index(&PathBuf::from(&args[2]))?;
            let root = PathBuf::from("cache").join("maps");
            let force = args.iter().any(|a| a == "--force");
            let named: Vec<String> = args[3..].iter().filter(|a| !a.starts_with("--")).cloned().collect();
            for m in cooked_maps(&root, &named)? {
                let path = root.join(format!("{m}.json"));
                let mut scene: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                let names: Vec<String> = scene["packages"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let mut levels = Vec::new();
                let mut missing = Vec::new();
                let mut gaps = 0;
                for n in &names {
                    let pkg = found.get(&n.to_ascii_lowercase()).and_then(|p| std::fs::read(p).ok().and_then(|b| upk::Package::from_bytes(n.clone(), p.clone(), b).ok()));
                    match pkg {
                        Some(p) => levels.push(std::sync::Arc::new(p)),
                        None => missing.push(n.clone()),
                    }
                }
                // (the one-shots' further speakers with no character attached: kept in their place)
                for (name, at, has) in dhcook::kismet::one_shots_with_gaps(&levels) {
                    let here = |a: &serde_json::Value| a["name"] == name.as_str() && (0..3).all(|i| a["position"][i].as_f64().is_some_and(|x| (x as f32 - at[i]).abs() < 0.02));
                    let ids: Vec<usize> = scene["kismet"]["actors"].as_array().into_iter().flatten().enumerate().filter(|(_, a)| here(a)).map(|(i, _)| i).collect();
                    for d in scene["kismet"]["dialogs"].as_array_mut().into_iter().flatten() {
                        let had: Vec<serde_json::Value> = d["others"].as_array().cloned().unwrap_or_default();
                        if !d["actor"].as_u64().is_some_and(|a| ids.contains(&(a as usize))) || had.len() != has.iter().filter(|h| **h).count() {
                            continue;
                        }
                        let mut had = had.into_iter();
                        d["others"] = has.iter().map(|h| if *h { had.next().unwrap_or_default() } else { serde_json::Value::Null }).collect();
                        gaps += 1;
                    }
                }
                let fresh = dhcook::kismet::dialog_trees_of(&levels);
                let Some(trees) = scene["kismet"]["dialog_trees"].as_array_mut() else { println!("{m}: no dialogue trees"); continue };
                let (mut at, mut matched, mut patched, mut added, mut differ) = (0usize, 0, 0, 0, 0);
                for (_, t) in &fresh {
                    let conv_paths: Vec<&str> = t.conversations.iter().map(|c| c.path.as_str()).collect();
                    // (the next cooked tree of that path whose conversations begin as these)
                    let Some(k) = (at..trees.len()).find(|&k| {
                        trees[k]["path"].as_str() == Some(t.path.as_str())
                            && trees[k]["conversations"].as_array().is_some_and(|cs| cs.len() <= conv_paths.len() && cs.iter().zip(&conv_paths).all(|(c, p)| c["path"].as_str() == Some(*p)))
                    }) else { continue };
                    at = k + 1;
                    matched += 1;
                    // (forced: its graph's nodes too, the same graph cooked by the cook's rules now)
                    if force {
                        let nodes = serde_json::to_value(&t.nodes)?;
                        if trees[k]["nodes"].as_array().map(|a| a.len()) == nodes.as_array().map(|a| a.len()) && trees[k]["nodes"] != nodes {
                            let old: Vec<dhcook::format::KDialogNode> = serde_json::from_value(trees[k]["nodes"].clone()).unwrap_or_default();
                            if serde_json::to_value(&old)? != nodes {
                                trees[k]["nodes"] = nodes;
                                patched += 1;
                            }
                        }
                    }
                    let convs = trees[k]["conversations"].as_array_mut().unwrap();
                    let had = convs.len();
                    let mut ok = true;
                    for (j, c) in t.conversations.iter().enumerate().take(had) {
                        // (who it is had with)
                        if let Some(p) = c.partner.as_deref().filter(|p| convs[j]["partner"] != *p) {
                            convs[j]["partner"] = p.into();
                            patched += 1;
                        }
                        let new = serde_json::to_value(&c.steps)?;
                        // (the cooked steps through the same types, so their numbers compare alike)
                        let Ok(old) = serde_json::from_value::<Vec<dhcook::format::KDialogStep>>(convs[j]["steps"].clone()).map(|s| serde_json::to_value(s)) else { continue };
                        let old = old?;
                        let (Some(old), Some(newa)) = (old.as_array(), new.as_array()) else { continue };
                        let end = serde_json::json!("End");
                        // (step for step, or with a last step going on where the cook had none)
                        let tail_goto = newa.len() == old.len() + 1 && newa.last().is_some_and(|n| n.get("Goto").is_some());
                        let same = (old.len() == newa.len() || tail_goto) && old.iter().zip(newa).all(|(o, n)| o == n || (*o == end && n.get("Goto").is_some()));
                        if !same && force {
                            convs[j]["steps"] = new;
                            patched += 1;
                            continue;
                        }
                        if !same {
                            differ += 1;
                            ok = false;
                            if std::env::var_os("DH_PATCH_LOG").is_some() {
                                let at = old.iter().zip(newa).position(|(o, n)| o != n && !(*o == end && n.get("Goto").is_some())).unwrap_or(old.len().min(newa.len()));
                                println!("  {} {}: {} steps cooked, {} now; first unlike at {at}: {:?} / {:?}", t.path, c.label, old.len(), newa.len(), old.get(at), newa.get(at));
                            }
                            continue;
                        }
                        if old != newa {
                            convs[j]["steps"] = new;
                            patched += 1;
                        }
                    }
                    if ok {
                        for c in &t.conversations[had..] {
                            convs.push(serde_json::to_value(c)?);
                            added += 1;
                        }
                    }
                }
                println!("{m}: {} of {} trees matched, {patched} conversations go on, {added} added, {differ} differ, {gaps} one-shots' speakers put in their places; packages missing {missing:?}", matched, fresh.len());
                if patched + added + gaps > 0 {
                    let tmp = path.with_extension("json.tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&scene)?)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        Some("kismetstats") => {
            // dhtool kismetstats: sequence op / variable classes over every map's levels
            init_classes();
            let cooked = COOKED.clone();
            let mut counts: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
            for m in dhcook::list_maps(&cooked) {
                let Ok(p) = upk::Package::open(&pkg_path(&m)) else { continue };
                let mut names = vec![m.clone()];
                names.extend(dhcook::streaming_levels(&p));
                let mut seen_in_map = std::collections::HashSet::new();
                for n in names {
                    let Ok(pkg) = upk::Package::open(&pkg_path(&n)) else { continue };
                    for i in 1..=pkg.exports.len() as i32 {
                        let c = pkg.class_name(i);
                        if c.contains("Seq") && !c.contains("Property") && c != "Class" {
                            let e = counts.entry(c.clone()).or_default();
                            e.0 += 1;
                            if seen_in_map.insert(c) { e.1 += 1; }
                        }
                    }
                }
            }
            let mut v: Vec<_> = counts.into_iter().collect();
            v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
            for (c, (n, maps)) in v { println!("{n:6} {maps:3} {c}"); }
        }
        Some("edgedump") => {
            // dhtool edgedump <blob>...: decoded keys as JSON lines (for validation)
            for f in &args[2..] {
                let a = dhcook::edge::EdgeAnim::decode(&std::fs::read(f)?)?;
                let tr = |v: &Vec<dhcook::edge::Track<[f32; 4]>>| v.iter().map(|t| format!("[{},{:?},{:?}]", t.joint, t.frames, t.values)).collect::<Vec<_>>().join(",");
                let tt = |v: &Vec<dhcook::edge::Track<[f32; 3]>>| v.iter().map(|t| format!("[{},{:?},{:?}]", t.joint, t.frames, t.values)).collect::<Vec<_>>().join(",");
                println!("{{\"file\":{:?},\"frames\":{},\"r\":[{}],\"t\":[{}],\"s\":[{}]}}", f, a.num_frames, tr(&a.rotations), tt(&a.translations), tt(&a.scales));
            }
        }
        Some("edgeskel") => {
            // dhtool edgeskel <pkg> <mesh name substring> <out file>: dump a mesh's Edge skeleton
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            for i in pkg.exports_of_class("SkeletalMesh").collect::<Vec<_>>() {
                if !pkg.obj_path(i).contains(&args[3]) { continue; }
                let m = dhcook::skeletal::read_skeletal_mesh(&pkg, i)?;
                println!("{} bones={} edge skeleton={} bytes", pkg.obj_path(i), m.bones.len(), m.edge_skeleton.len());
                std::fs::write(&args[4], &m.edge_skeleton)?;
                let names: Vec<String> = m.bones.iter().map(|b| format!("{} {} {:?} {:?}", b.name, b.parent, b.rotation, b.position)).collect();
                std::fs::write(format!("{}.bones.txt", args[4]), names.join("
"))?;
                break;
            }
        }
        Some("parseall") => {
            init_classes();
            for name in &args[2..] {
                let pkg = upk::Package::open(&pkg_path(name))?;
                let mut fails = std::collections::BTreeMap::new();
                let mut n = 0;
                for i in 1..=pkg.exports.len() as i32 {
                    let cls = pkg.class_name(i);
                    if cls == "Class" || pkg.exports[i as usize - 1].size == 0 { continue; }
                    // skip script/struct objects (not property-serialized the same way)
                    if matches!(cls.as_str(), "Function" | "State" | "ScriptStruct" | "Enum" | "Const" | "Package" | "TextBuffer") || cls.ends_with("Property") { continue; }
                    n += 1;
                    if let Err(e) = upk::read_object(&pkg, i) {
                        let ent = fails.entry(cls.clone()).or_insert((0, String::new()));
                        ent.0 += 1;
                        if ent.1.is_empty() { ent.1 = format!("{} : {e:#}", pkg.obj_path(i)); }
                    }
                }
                println!("== {name}: {n} objects, {} failing classes", fails.len());
                for (k, (c, ex)) in fails { println!("  {c:5} {k}  e.g. {ex}"); }
            }
        }
        Some("texfile") => {
            let tf = dhcook::format::TexFile::read(std::path::Path::new(&args[2]))?;
            use dhcook::format::TexFormat as F;
            let pf = match tf.format { F::Bc1 => upk::texture::PixelFormat::Dxt1, F::Bc2 => upk::texture::PixelFormat::Dxt3, F::Bc3 => upk::texture::PixelFormat::Dxt5, F::Bc5 => upk::texture::PixelFormat::Bc5, F::R8 => upk::texture::PixelFormat::G8, _ => upk::texture::PixelFormat::Bgra8 };
            let rgba = if tf.format == F::Rgba8 { tf.mips[0].clone() } else { dhcook::decode_rgba(pf, tf.width, tf.height, &tf.mips[0])? };
            image::save_buffer(&args[3], &rgba, tf.width, tf.height, image::ColorType::Rgba8)?;
            println!("{:?} {}x{} mips={}", tf.format, tf.width, tf.height, tf.mips.len());
        }
        Some("smca") => {
            // dhtool smca <pkg>: collection components with their own transform props
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            for a in pkg.exports_of_class("StaticMeshCollectionActor").collect::<Vec<_>>() {
                let od = upk::read_object(&pkg, a)?;
                let comps = upk::props::object_array(&pkg, &od.props, "StaticMeshComponents");
                let mut r = od.reader;
                for c in comps {
                    let mut m = [0f32; 16];
                    for x in m.iter_mut() { *x = r.f32()?; }
                    if c <= 0 { continue; }
                    let cp = upk::read_object(&pkg, c)?.props;
                    let s3 = cp.vector("Scale3D");
                    let s = cp.float("Scale");
                    let t = cp.vector("Translation");
                    let rot = cp.get("Rotation").is_some();
                    if s3.is_none() && s.is_none() && t.is_none() && !rot { continue; }
                    let len = |i: usize| (m[i * 4] * m[i * 4] + m[i * 4 + 1] * m[i * 4 + 1] + m[i * 4 + 2] * m[i * 4 + 2]).sqrt();
                    let mesh = cp.object("StaticMesh").map(|o| pkg.obj_path(o)).unwrap_or_default();
                    println!("{} {mesh} s3={s3:?} s={s:?} t={t:?} rot={rot} | matrix row scales {:.3} {:.3} {:.3}", pkg.obj_path(c), len(0), len(1), len(2));
                }
            }
        }
        Some("statics") => {
            // dhtool statics <pkgs> <material instance>: scan native data for static switch entries
            let assets = dhcook::resolver::Assets::new(COOKED.as_path())?;
            assets.init_class_registry();
            assets.load_globals();
            for name in args[2].split(',') {
                if let Some(p) = assets.package(name) {
                    assets.add_search(p);
                }
            }
            let mut cur = assets.find(&args[3]);
            while let Some(o) = cur.take() {
                let od = upk::read_object(&o.pkg, o.idx)?;
                let e = &o.pkg.exports[o.idx as usize - 1];
                let (start, end) = (od.reader.pos, e.offset + e.size);
                let d = &o.pkg.data;
                println!("== {} ({}): native {} bytes", o.path(), o.pkg.name, end - start);
                let mut i = start;
                while i + 16 <= end {
                    let idx = i32::from_le_bytes(d[i..i + 4].try_into().unwrap());
                    let num = i32::from_le_bytes(d[i + 4..i + 8].try_into().unwrap());
                    if idx > 0 && (idx as usize) < o.pkg.names.len() && num == 0 {
                        let n = &o.pkg.names[idx as usize];
                        if n != "None" && !n.starts_with("Pt_") {
                            let v = u32::from_le_bytes(d[i + 8..i + 12].try_into().unwrap());
                            let ov = u32::from_le_bytes(d[i + 12..i + 16].try_into().unwrap());
                            println!("  @{} {n} value={v} override={ov}", i - start);
                            i += 8;
                            continue;
                        }
                    }
                    i += 4;
                }
                cur = od.props.object("Parent").and_then(|p| assets.resolve(&o.pkg, p));
            }
        }
        Some("rootkeys") => {
            // dhtool rootkeys <pkg> <AnimSet export> [sequence filter] [track index]: each
            // sequence's first and last translation keys of one track (default the first: the
            // root), as decoded, in uu
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let idx: i32 = match args[3].parse() { Ok(i) => i, Err(_) => pkg.find_export(&args[3]).expect("no such export") };
            let filter = args.get(4).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            let joint: u16 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(0);
            let od = upk::read_object(&pkg, idx)?;
            for s in upk::props::object_array(&pkg, &od.props, "Sequences") {
                let so = upk::read_object(&pkg, s)?;
                let name = so.props.name("SequenceName").unwrap_or("?").to_string();
                if !name.to_ascii_lowercase().contains(&filter) {
                    continue;
                }
                let mut r = so.reader;
                let _ = r.i32()?;
                let n = r.i32()? as usize;
                let Ok(a) = dhcook::edge::EdgeAnim::decode(r.bytes(n)?) else { continue };
                for t in a.translations.iter().filter(|t| t.joint == joint) {
                    println!("{name}: joint {} keys {} first {:?} last {:?}", t.joint, t.values.len(), t.values.first(), t.values.last());
                }
            }
        }
        Some("animset") => {
            // dhtool animset <pkg> <AnimSet export> <outdir>: dump every sequence's Edge blob
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let idx: i32 = match args[3].parse() { Ok(i) => i, Err(_) => pkg.find_export(&args[3]).expect("no such export") };
            let out = std::path::PathBuf::from(&args[4]);
            std::fs::create_dir_all(&out)?;
            let od = upk::read_object(&pkg, idx)?;
            let mut bones = Vec::new();
            if let Some(upk::Value::Array { count, offset, .. }) = od.props.get("TrackBoneNames") {
                let mut r = upk::Reader::at(&pkg.data, *offset);
                for _ in 0..*count { bones.push(pkg.read_name(&mut r)?); }
            }
            std::fs::write(out.join("bones.txt"), bones.join("
"))?;
            for s in upk::props::object_array(&pkg, &od.props, "Sequences") {
                let so = upk::read_object(&pkg, s)?;
                let name = so.props.name("SequenceName").unwrap_or("?").to_string();
                let frames = so.props.get("NumFrames").and_then(|v| if let upk::Value::Int(i) = v { Some(*i) } else { None }).unwrap_or(0);
                let len = so.props.float("SequenceLength").unwrap_or(0.0);
                let mut r = so.reader;
                let raw = r.i32()?;
                let n = r.i32()? as usize;
                let blob = r.bytes(n)?.to_vec();
                let joints = dhcook::edge::EdgeAnim::decode(&blob).map(|a| a.num_joints as i64).unwrap_or(-1);
                println!("{s} {name} frames={frames} len={len} raw={raw} blob={n} joints={joints}");
                std::fs::write(out.join(format!("{name}.bin")), &blob)?;
            }
        }
        Some("graph") => {
            // dhtool graph <pkg> <material export> [input]: material expression tree
            init_classes();
            let pkg = upk::Package::open(&pkg_path(&args[2]))?;
            let idx: i32 = match args[3].parse() { Ok(i) => i, Err(_) => pkg.find_export(&args[3]).expect("no such export") };
            let props = upk::read_object(&pkg, idx)?.props;
            let roots: Vec<String> = match args.get(4) {
                Some(r) => vec![r.clone()],
                None => props.0.iter().filter(|p| matches!(p.value, upk::Value::Struct(..))).map(|p| p.name.clone()).collect(),
            };
            for r in roots {
                if let Some(upk::Value::Struct(_, sub)) = props.get(&r) {
                    println!("{r}:");
                    graph_input(&pkg, &upk::Props(sub.clone()), 1, &mut Vec::new());
                }
            }
        }
        Some("mat") => {
            // dhtool mat <map> <material path>: resolved parameters of a material
            let assets = dhcook::resolver::Assets::new(COOKED.as_path())?;
            assets.init_class_registry();
            assets.load_globals();
            for name in args[2].split(',') {
                if let Some(p) = assets.package(name) {
                    assets.add_search(p);
                }
            }
            let o = assets.find(&args[3]).ok_or_else(|| anyhow::anyhow!("not found"))?;
            if let Some(path) = args.get(4) {
                // dhtool mat <pkgs> <material> <object>: locate any object and list its children
                let t = assets.find(path).ok_or_else(|| anyhow::anyhow!("object not found"))?;
                println!("{} in package {} (export {})", t.path(), t.pkg.name, t.idx);
                for i in 1..=t.pkg.exports.len() as i32 {
                    if t.pkg.obj_outer(i) == t.idx {
                        println!("  {:6} {:40} {}", i, t.pkg.class_name(i), t.pkg.obj_path(i));
                    }
                }
                return Ok(());
            }
            let rm = dhcook::materials::resolve_material(&assets, &o);
            println!("chain: {:?}\nblend {:?} two_sided {} unlit {}", rm.chain, rm.blend, rm.two_sided, rm.unlit);
            for (n, t) in &rm.textures { println!("  tex {n} = {}", t.path()); }
            for (n, v) in &rm.vectors { println!("  vec {n} = {v:?}"); }
            for (n, v) in &rm.scalars { println!("  scalar {n} = {v}"); }
            for t in &rm.unnamed { println!("  unnamed {}", t.path()); }
            for (n, v) in &rm.switches { if *v { println!("  switch {n}"); } }
            for (n, v) in &rm.masks { println!("  mask {n} = {v:?}"); }
        }
        _ => eprintln!("usage: dhtool list|imports|classes|hex <pkg> ..."),
    }
    Ok(())
}

fn dump_props(pkg: &upk::Package, props: &upk::Props, depth: usize) {
    let ind = "  ".repeat(depth);
    for p in &props.0 {
        let v = match &p.value {
            upk::Value::Object(o) => format!("{} ({})", pkg.obj_path(*o), o),
            upk::Value::Struct(n, sub) => {
                println!("{ind}{}[{}] {}: struct {} {{", p.name, p.index, p.ty, n);
                dump_props(pkg, &upk::Props(sub.clone()), depth + 1);
                println!("{ind}}}");
                continue;
            }
            upk::Value::Array { count, offset, size } => {
                // arrays of tagged structs: expand when they parse cleanly
                if *count > 0 && *size >= count * 9 && depth < 8 {
                    if let Ok(items) = upk::props::parse_struct_array(pkg, *offset, *size, *count) {
                        if items.iter().all(|i| !i.0.is_empty()) {
                            println!("{ind}{}[{}] {}: array[{count}] of struct", p.name, p.index, p.ty);
                            for (k, it) in items.iter().enumerate() {
                                println!("{ind}  [{k}] {{");
                                dump_props(pkg, it, depth + 2);
                                println!("{ind}  }}");
                            }
                            continue;
                        }
                    }
                }
                let d = &pkg.data[*offset..*offset + (*size).min(48)];
                format!("array[{count}] {size}b {:02x?}", d)
            }
            other => format!("{:?}", other),
        };
        println!("{ind}{}[{}] {}: {}", p.name, p.index, p.ty, v);
    }
}

fn decode_rgba(f: upk::texture::PixelFormat, w: u32, h: u32, d: &[u8]) -> Vec<u8> {
    use upk::texture::PixelFormat as P;
    let mut out = vec![0u8; (w * h * 4) as usize];
    let fmt = match f {
        P::Dxt1 => Some(texpresso::Format::Bc1),
        P::Dxt3 => Some(texpresso::Format::Bc2),
        P::Dxt5 => Some(texpresso::Format::Bc3),
        P::Bc5 => Some(texpresso::Format::Bc5),
        _ => None,
    };
    if let Some(fmt) = fmt {
        fmt.decompress(d, w as usize, h as usize, &mut out);
    } else if f == P::Bgra8 {
        for (i, c) in d.chunks(4).enumerate().take((w * h) as usize) { out[i*4..i*4+4].copy_from_slice(&[c[2], c[1], c[0], c[3]]); }
    } else if f == P::G8 {
        for (i, c) in d.iter().enumerate().take((w * h) as usize) { out[i*4..i*4+4].copy_from_slice(&[*c, *c, *c, 255]); }
    }
    out
}

/// The packages under a folder by lower-case name (`<name>.upk`, or TFC Installer's
/// `<name>.upkBackup`): the first by sorted path, so its first backup set's.
fn package_index(dir: &std::path::Path) -> Result<std::collections::HashMap<String, PathBuf>> {
    let mut found: std::collections::HashMap<String, PathBuf> = Default::default();
    let mut stack = vec![dir.to_path_buf()];
    let mut files = Vec::new();
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)?.flatten() {
            let p = e.path();
            if p.is_dir() { stack.push(p); } else { files.push(p); }
        }
    }
    files.sort();
    for p in files {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let stem = name.strip_suffix(".upkBackup").or_else(|| name.strip_suffix(".upk"));
        if let Some(s) = stem { found.entry(s.to_ascii_lowercase()).or_insert(p); }
    }
    Ok(found)
}

/// The cooked maps named (lower-case), else all of them.
fn cooked_maps(root: &std::path::Path, named: &[String]) -> Result<Vec<String>> {
    if !named.is_empty() {
        return Ok(named.iter().map(|m| m.to_ascii_lowercase()).collect());
    }
    let mut v: Vec<String> = std::fs::read_dir(root)?.flatten().filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".json")).map(str::to_string)).collect();
    v.sort();
    Ok(v)
}

fn init_classes() {
    let pk: Vec<upk::Package> = ["Core", "Engine", "GameFramework", "DishonoredGame", "AkAudio", "GFxUI"]
        .iter()
        .filter_map(|n| upk::Package::open(&pkg_path(n)).ok())
        .collect();
    let refs: Vec<&upk::Package> = pk.iter().collect();
    let set = upk::props::component_classes_from(&refs);
    log::info!("{} component classes", set.len());
    upk::props::set_component_classes(set);
}

fn graph_input(pkg: &upk::Package, input: &upk::Props, depth: usize, stack: &mut Vec<i32>) {
    let ind = "  ".repeat(depth);
    let Some(e) = input.object("Expression") else { return };
    let mask: Vec<String> = ["MaskR", "MaskG", "MaskB", "MaskA"]
        .iter()
        .filter(|m| matches!(input.get(m), Some(upk::Value::Int(1)) | Some(upk::Value::Bool(true))))
        .map(|m| m[4..].to_string())
        .collect();
    let cls = pkg.class_name(e).replace("MaterialExpression", "");
    if stack.contains(&e) || depth > 40 {
        println!("{ind}{cls} #{e} (cycle/deep)");
        return;
    }
    let Ok(od) = upk::read_object(pkg, e) else { println!("{ind}{cls} #{e} <unreadable>"); return };
    let mut info = Vec::new();
    for p in &od.props.0 {
        match (&p.name[..], &p.value) {
            (_, upk::Value::Struct(n, _)) if n == "ExpressionInput" => {}
            ("ParameterName", v) | ("ExpressionGUID", v) if matches!(v, upk::Value::Struct(..)) => {}
            ("ParameterName", upk::Value::Name(n)) => info.push(format!("'{n}'")),
            ("Texture", upk::Value::Object(o)) => info.push(format!("tex={}", pkg.obj_path(*o))),
            ("Material", _) | ("EditorX", _) | ("EditorY", _) | ("ExpressionGUID", _) | ("Desc", _) | ("bIsParameterExpression", _) => {}
            (n, v) => info.push(format!("{n}={v:?}")),
        }
    }
    println!("{ind}{cls}{} #{e} {}", if mask.is_empty() { String::new() } else { format!(".{}", mask.join("")) }, info.join(" "));
    stack.push(e);
    for p in &od.props.0 {
        if let upk::Value::Struct(n, sub) = &p.value {
            if n == "ExpressionInput" {
                let sp = upk::Props(sub.clone());
                if sp.object("Expression").is_some() {
                    println!("{ind}  [{}]", p.name);
                    graph_input(pkg, &sp, depth + 2, stack);
                }
            }
        }
    }
    stack.pop();
}
