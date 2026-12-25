//! `flint themes`: the shared themes, from the command line. The window's Palettes ▸ Themes does
//! the same through the same `flint_core::theme` functions.

use flint_core::palette::Have;
use flint_core::theme::{self, Outcome, DIR_NAME};
use std::path::PathBuf;

pub fn run(args: &[String]) -> Result<(), String> {
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["editor"] => {
            let target = flint_gui::themes::editor_target();
            println!("opening {target}");
            flint_gui::themes::open(&target);
            Ok(())
        }
        ["install", id, volume] => {
            let root = PathBuf::from(volume);
            if !root.is_dir() {
                return Err(format!("{volume} is not there: give the player's internal memory, like E:\\"));
            }
            let files = theme::read_index()?
                .into_iter()
                .find(|(i, _)| i == id)
                .ok_or_else(|| format!("no shared theme `{id}`: `flint themes` lists them"))?
                .1;
            let dir = flint_core::stats::drive_root(&root).join(DIR_NAME);
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let o = theme::install_shared(&dir, id, &files)?;
            println!("{}", theme::say(id, o));
            if o == Outcome::Different {
                return Err(format!("{id} was not installed"));
            }
            Ok(())
        }
        [] | [_] if !args.first().is_some_and(|a| a == "install") => {
            let root = args.first().map(|v| flint_core::stats::drive_root(v.as_ref()).join(DIR_NAME));
            let items = theme::read_shared(root.as_deref(), &mut |_, _| true)?;
            if items.is_empty() {
                println!("No shared themes yet. See {}", theme::SITE);
            }
            for t in items {
                let state = match (&root, t.have) {
                    (None, _) | (_, Have::Absent) => "",
                    (_, Have::Same) => "  installed",
                    (_, Have::Different) => "  yours differs",
                };
                println!("{:<24}{}{state}", t.id, t.name);
            }
            Ok(())
        }
        _ => Err("usage: flint themes [<volume>] | install <id> <volume> | editor".into()),
    }
}
