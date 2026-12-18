//! Tests of what the engine keeps for the user between applications: the chosen fonts, the
//! configuration being edited, the settings and the journal of what it changed.

use std::fs;
use std::path::PathBuf;

use typeface_droplet::{
    Action, Assignment, Category, Config, Face, FontEntry, FontSource, FontStore, Journal, Log, Matcher, Pattern, Role, Rule, Selection, Settings, Slot,
    Workspace,
};

fn temporary(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("droplet-workspace-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn sha(seed: char) -> String {
    seed.to_string().repeat(64)
}

fn rule(family: &str, role: &str) -> Rule {
    Rule { matcher: Matcher::Family(Pattern::new(family)), action: Action::Replace(role.to_string()) }
}

fn role(name: &str, font: char) -> Role {
    Role { name: name.to_string(), faces: vec![Face { font: sha(font), style: None, weight: None, axes: Default::default() }], axes: Default::default() }
}

fn config() -> Config {
    let mut config = Config::empty();
    config.fonts = vec![
        FontEntry { id: sha('a'), source: FontSource::file("/fonts/a.ttf"), index: 0, rename: None },
        FontEntry { id: sha('b'), source: FontSource::file("/fonts/b.ttf"), index: 0, rename: None },
    ];
    config.roles = vec![role("sans", 'a'), role("serif", 'b')];
    config.rules = vec![rule("sans-serif", "sans"), rule("serif", "serif"), rule("google-sans*", "sans")];
    config
}

#[test]
fn slots_are_written_by_category_and_style_and_nothing_else() {
    let names: Vec<String> = Slot::ALL.iter().map(Slot::to_string).collect();
    assert_eq!(names, ["sans", "sans-italic", "serif", "serif-italic", "mono", "mono-italic"]);
    for slot in Slot::ALL {
        assert_eq!(slot.to_string().parse::<Slot>(), Ok(slot));
    }
    for text in ["", "Sans", "sans-", "italic", "sans-bold", "mono-italic-italic"] {
        assert!(text.parse::<Slot>().is_err(), "{text:?}");
    }
    assert_eq!(serde_json::to_value(Slot { category: Category::Serif, italic: true }).unwrap(), serde_json::json!("serif-italic"));
}

#[test]
fn a_selection_changes_one_slot_at_a_time() {
    let sans = Slot { category: Category::Sans, italic: false };
    let mono = Slot { category: Category::Mono, italic: true };
    let selection = Selection::default().with(sans, Some(sha('a'))).with(mono, Some(sha('b')));
    assert_eq!(selection.font(sans), Some(&sha('a')));
    assert_eq!(selection.font(mono), Some(&sha('b')));
    let emptied = selection.with(sans, None);
    assert_eq!(emptied.font(sans), None);
    assert_eq!(emptied.font(mono), Some(&sha('b')), "the other slots stay");
    assert_eq!(selection.font(sans), Some(&sha('a')), "the selection it came from is unchanged");
}

#[test]
fn an_assignment_goes_first_and_replaces_the_rule_of_the_same_family() {
    let mut config = config();
    config.assign("serif", Assignment::Role("sans".to_string()));
    assert_eq!(config.rules[0], rule("serif", "sans"));
    assert_eq!(config.rules.iter().filter(|rule| rule.matcher == Matcher::Family(Pattern::new("serif"))).count(), 1);
    assert_eq!(config.rules.len(), 3);
    // A font gets a role of its own, named after the family, never one that exists.
    config.roles.push(role("arial", 'a'));
    config.assign("arial", Assignment::Font(sha('b')));
    assert_eq!(config.rules[0], rule("arial", "arial (2)"));
    let made = config.role("arial (2)").unwrap();
    assert_eq!(made.faces.iter().map(|face| face.font.clone()).collect::<Vec<_>>(), [sha('b')]);
}

#[test]
fn rules_move_within_the_list_and_never_past_its_ends() {
    let mut config = config();
    let last = rule("google-sans*", "sans");
    assert!(config.move_rule(&last, -2));
    assert_eq!(config.rules[0], last);
    assert!(!config.move_rule(&last, -1), "past the start");
    assert!(!config.move_rule(&last, 3), "past the end");
    assert!(!config.move_rule(&rule("missing", "sans"), 0), "a rule that is not there");
    assert!(!config.move_rule(&last, i64::MIN));
    assert!(!config.move_rule(&last, i64::MAX));
    assert_eq!(config.rules[0], last, "a refused move changes nothing");
    config.insert_rule(Some(99), rule("end", "sans"));
    assert_eq!(config.rules.last(), Some(&rule("end", "sans")));
    config.insert_rule(Some(1), rule("second", "sans"));
    assert_eq!(config.rules[1], rule("second", "sans"));
}

#[test]
fn roles_are_renamed_and_removed_with_every_use() {
    let mut config = config();
    let mut renamed = role("text", 'a');
    renamed.axes.insert("wght".to_string(), 500.0);
    config.replace_role("sans", renamed.clone());
    assert!(config.role("sans").is_none());
    assert_eq!(config.role("text"), Some(&renamed));
    assert_eq!(config.rules[0], rule("sans-serif", "text"));
    assert_eq!(config.rules[2], rule("google-sans*", "text"));
    config.delete_role("text");
    assert!(config.role("text").is_none());
    assert_eq!(config.rules, [rule("serif", "serif")], "rules left with nothing to do are removed");
    assert_eq!(config.unique_role_name("serif"), "serif (2)");
    assert_eq!(config.unique_role_name("mono"), "mono");
}

#[test]
fn the_digest_follows_what_applying_changes_and_nothing_else() {
    let config = config();
    let digest = config.digest();
    assert_eq!(digest.len(), 64);
    assert!(digest.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_eq!(config.clone().digest(), digest);
    // Where the files are does not matter, nor fonts no role uses, nor their order.
    let mut moved = config.clone();
    moved.fonts[0].source = FontSource::file("/elsewhere/a.ttf");
    moved.fonts.reverse();
    moved.fonts.push(FontEntry { id: sha('c'), source: FontSource::file("/fonts/c.ttf"), index: 0, rename: None });
    assert_eq!(moved.digest(), digest);
    // Every part of what is applied does.
    let mut renamed = config.clone();
    renamed.fonts[0].rename = Some("Roboto".to_string());
    let mut reordered = config.clone();
    reordered.rules.swap(0, 1);
    let mut guarded = config.clone();
    guarded.guard_seconds += 1;
    let mut restarted = config.clone();
    restarted.restart.push("com.example".to_string());
    let mut refaced = config.clone();
    refaced.roles[1].faces[0].font = sha('a');
    for changed in [renamed, reordered, guarded, restarted, refaced] {
        assert_ne!(changed.digest(), digest);
    }
}

#[test]
fn settings_keep_fields_of_newer_versions_and_refuse_files_they_cannot_read() {
    let directory = temporary("settings");
    let path = directory.join("settings.json");
    assert_eq!(Settings::load(&path).unwrap(), None);
    fs::write(&path, r#"{"version": 1, "bootHook": false, "futureChoice": {"a": [1, 2]}}"#).unwrap();
    let settings = Settings::load(&path).unwrap().unwrap();
    assert!(!settings.boot_hook);
    assert!(settings.apply_after_boot, "a missing field gets its default");
    settings.save(&path).unwrap();
    let written: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["futureChoice"], serde_json::json!({ "a": [1, 2] }));
    fs::write(&path, "{\"bootHook\": ").unwrap();
    assert!(Settings::load(&path).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{\"bootHook\": ", "a file that cannot be read is left as it is");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn settings_name_fonts_and_follow_renewed_ids() {
    let mut settings = Settings::default();
    settings.set_name(&sha('a'), Some("Body"));
    assert_eq!(settings.name(&sha('a')), Some(&"Body".to_string()));
    settings.renew(&[(sha('a'), sha('b'))].into_iter().collect());
    assert_eq!(settings.name(&sha('a')), None);
    assert_eq!(settings.name(&sha('b')), Some(&"Body".to_string()));
    settings.set_name(&sha('b'), None);
    assert_eq!(settings.name(&sha('b')), None);
}

#[test]
fn the_journal_removes_only_the_directories_the_engine_created_while_they_are_empty() {
    let directory = temporary("journal");
    let store = FontStore::new(directory.join("store"), None);
    let existing = directory.join("existing");
    fs::create_dir(&existing).unwrap();
    let created = directory.join("hooks/created");
    let used = directory.join("used");
    for path in [&existing, &created, &used] {
        Journal::create_directory(&store, path, 0o755).unwrap();
        assert!(path.is_dir());
    }
    fs::write(used.join("other.sh"), "").unwrap();
    let journal = Journal::load(&store).unwrap();
    assert_eq!(journal.created_directories, [created.clone(), used.clone()], "a directory that existed is not recorded");
    let mut log = Log::new(None);
    journal.restore(&mut log);
    assert!(existing.is_dir());
    assert!(!created.exists());
    assert!(used.join("other.sh").is_file(), "files another program put there stay");
    journal.restore(&mut log);
    fs::write(Journal::path(&store), "not json").unwrap();
    assert!(Journal::load(&store).is_err(), "an unreadable journal is never taken as an empty one");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_workspace_starts_with_the_recommended_configuration_and_keeps_the_edits() {
    let directory = temporary("open");
    let store = FontStore::new(directory.join("store"), None);
    let mut log = Log::new(None);
    assert!(!Workspace::exists(&store));
    let mut workspace = Workspace::open(&store, None, &mut log).unwrap();
    assert!(Workspace::exists(&store));
    assert!(!workspace.settings.customized);
    workspace
        .customize(|config| {
            config.components.push("com.example/.Provider".to_string());
            Ok(())
        })
        .unwrap();
    assert!(workspace.settings.customized);
    workspace.save(&store).unwrap();
    let reopened = Workspace::open(&store, None, &mut log).unwrap();
    assert_eq!(reopened.config, workspace.config);
    assert!(reopened.settings.customized);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_draft_that_cannot_be_read_is_set_aside_and_never_overwritten() {
    let directory = temporary("unreadable");
    let store = FontStore::new(directory.join("store"), None);
    let mut log = Log::new(None);
    Workspace::open(&store, None, &mut log).unwrap();
    fs::write(Workspace::draft_path(&store), "{\"version\": 99}").unwrap();
    let workspace = Workspace::open(&store, None, &mut log).unwrap();
    let aside = workspace.set_aside.clone().expect("the draft is set aside");
    assert_eq!(fs::read_to_string(&aside).unwrap(), "{\"version\": 99}");
    assert!(aside.to_string_lossy().ends_with(Workspace::UNREADABLE_SUFFIX));
    assert!(Workspace::draft_path(&store).is_file(), "a new draft takes its place");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn an_edit_is_refused_only_for_the_problems_it_brings() {
    let directory = temporary("edit");
    let store = FontStore::new(directory.join("store"), None);
    let mut log = Log::new(None);
    let mut workspace = Workspace::open(&store, None, &mut log).unwrap();
    let before = workspace.config.clone();
    let result = workspace.customize(|config| {
        config.rules.push(rule("serif", "no such role"));
        Ok(())
    });
    assert!(result.is_err());
    assert_eq!(workspace.config, before, "a refused edit changes nothing");
    fs::remove_dir_all(directory).unwrap();
}
