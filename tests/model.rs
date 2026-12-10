//! The core's generated programs of several mods (`patina_fuzz::multi`: calls
//! between mods, failures undone across them, traits offered across them, `if mod`,
//! and events between them), run on this host and compared with the transcript the
//! core's model says they give, the one its toy host's three runners give.
//!
//! A program is written for the toy host: each mod `m<k>` one `pub actor A<k>`, with
//! `on start` and `on tick`. Here each is a mod of one script, `on spawn` and `on
//! update`, and one entity carries every loaded mod's script, in the mods' order: a
//! frame runs every `on spawn` and then every `on update`, as the toy runs every
//! start and then its first tick. A mod the program leaves unloaded is built with the
//! others for its interface, which its optional dependents carry instead.

mod support;

use patina_bevy::{PatinaMod, PatinaPlugin, PatinaWorld, build};
use patina_fuzz::multi::{self, Program};
use patina_fuzz::rng::Rng;
use support::{app_of, lines, spawn};

/// How many generated programs the test runs, and the seed it draws them from.
const PROGRAMS: u64 = 40;
const SEED: u64 = 33;

/// Each mod's text in `p`'s source, in order, written for this host.
fn texts(p: &Program) -> Vec<String> {
    let src = p.source();
    let mut texts: Vec<String> = Vec::new();
    for line in src.lines().skip(1) {
        if line.starts_with("// mod ") {
            texts.push(String::new());
        } else if let Some(t) = texts.last_mut() {
            t.push_str(line);
            t.push('\n');
        }
    }
    (texts.into_iter())
        .map(|t| {
            t.replace("pub actor ", "pub script ")
                .replace("    on start {", "    on spawn {")
                .replace("    on tick {", "    on update {")
        })
        .collect()
}

/// Mod `k` of `p`, its text `text`: its dependencies as the program says, and the
/// interfaces of the optional ones it leaves unloaded.
fn mod_of(p: &Program, k: usize, text: &str, faces: &[String]) -> PatinaMod {
    let mut m = PatinaMod::new(&format!("m{k}"), "0.1.0")
        .expect("a name")
        .script("main.pta", text);
    for (&d, &optional) in &p.mods[k].deps {
        let name = format!("m{d}");
        m = if optional {
            m.uses_optional(&name, "0.1")
        } else {
            m.uses(&name, "0.1")
        }
        .expect("a dependency");
        if let Some(face) = faces.get(d).filter(|_| p.mods[d].unloaded) {
            m = m.dep_interface(&name, face.clone());
        }
    }
    m
}

/// What `p` prints on this host, in the model's form: the lines, what the last
/// mod's `report` gives, then each loaded mod's.
fn run(p: &Program) -> Result<String, String> {
    // A program whose plan has no tick still runs a frame: its starts.
    let mut p = p.clone();
    if p.ticks == 0 {
        for m in &mut p.mods {
            m.tick = None;
        }
    }
    let texts = texts(&p);
    let every: Vec<PatinaMod> = (0..texts.len())
        .map(|k| mod_of(&p, k, &texts[k], &[]))
        .collect();
    let faces: Vec<String> = (build(&every)
        .map_err(|e| format!("all loaded: {e}"))?
        .mods())
    .iter()
    .map(|m| m.interface_text())
    .collect::<Vec<_>>();
    // The set's order is the program's: each mod uses only the ones before it.
    let loaded: Vec<usize> = (0..texts.len()).filter(|&k| !p.mods[k].unloaded).collect();
    let mods: Vec<PatinaMod> = (loaded.iter())
        .map(|&k| mod_of(&p, k, &texts[k], &faces))
        .collect();
    build(&mods).map_err(|e| format!("as loaded: {e}"))?;
    let mut app = app_of(&mods, PatinaPlugin::DEFAULT_FUEL);
    let scripts: Vec<String> = loaded.iter().map(|k| format!("m{k}::A{k}")).collect();
    let names: Vec<&str> = scripts.iter().map(String::as_str).collect();
    let e = spawn(&mut app, &names);
    for _ in 0..p.ticks.max(1) {
        app.update();
    }
    let mut out = String::new();
    for l in lines(&mut app) {
        out += &l;
        out.push('\n');
    }
    let world = app.world_mut();
    out += &format!("= {}\n", world.run_script(e, &p.report())?);
    for k in loaded {
        out += &format!("m{k} = {}\n", world.run_script(e, &multi::report(k))?);
    }
    Ok(out)
}

#[test]
fn generated_programs_of_several_mods_print_what_the_model_says() {
    let mut failed = Vec::new();
    for i in 0..PROGRAMS {
        let p = multi::program(&mut Rng::case(SEED, i));
        let want = p.expected();
        match run(&p) {
            Ok(got) if got == want => {}
            Ok(got) => failed.push(format!(
                "case {i}: this host and the model disagree\n{}--- here\n{got}--- the model\n{want}",
                p.source()
            )),
            Err(why) => failed.push(format!("case {i}: {why}\n{}", p.source())),
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {PROGRAMS} programs:\n{}",
        failed.len(),
        failed.join("\n")
    );
}
