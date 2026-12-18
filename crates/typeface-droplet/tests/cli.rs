//! Tests of the command line as the application, the boot hook and users call it: every command
//! prints one JSON object, and the forms that hooks of earlier versions run keep working.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

struct Run {
    status: i32,
    output: Value,
    stderr: String,
}

fn run(store: &Path, arguments: &[&str]) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_typeface-droplet"));
    command.arg("--store").arg(store).args(arguments);
    run_command(command)
}

fn run_command(mut command: Command) -> Run {
    let output = command.output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1, "one line of JSON: {stdout}");
    Run { status: output.status.code().unwrap(), output: serde_json::from_str(&stdout).unwrap(), stderr: String::from_utf8(output.stderr).unwrap() }
}

fn ok(store: &Path, arguments: &[&str]) -> Value {
    let run = run(store, arguments);
    assert_eq!(run.status, 0, "{arguments:?}: {}", run.output);
    assert_eq!(run.output["ok"], true);
    run.output["result"].clone()
}

fn refused(store: &Path, arguments: &[&str]) -> Value {
    let run = run(store, arguments);
    assert_eq!(run.status, 1, "{arguments:?}: {}", run.output);
    assert_eq!(run.output["ok"], false);
    run.output["error"].clone()
}

fn usage(arguments: &[&str]) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_typeface-droplet"));
    command.args(arguments);
    let run = run_command(command);
    assert_eq!(run.status, 2, "{arguments:?}: {}", run.output);
    assert_eq!(run.output["ok"], false);
    assert_eq!(run.output["error"]["kind"], "usage");
    assert!(!run.stderr.is_empty(), "the usage is told on standard error");
    run
}

fn temporary(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("droplet-cli-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

/// A minimal single-face TrueType font with head, name and OS/2 tables, named `family`.
fn synthetic_font(family: &str) -> Vec<u8> {
    let utf16 = |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_be_bytes).collect() };
    let mut name = Vec::new();
    let records = [(1u16, utf16(family)), (2, utf16("Regular")), (4, utf16(family)), (6, utf16(&family.replace(' ', "")))];
    for field in [0u16, records.len() as u16, (6 + records.len() * 12) as u16] {
        name.extend_from_slice(&field.to_be_bytes());
    }
    let mut storage = Vec::new();
    for (id, value) in &records {
        for field in [3u16, 1, 0x409, *id, value.len() as u16, storage.len() as u16] {
            name.extend_from_slice(&field.to_be_bytes());
        }
        storage.extend_from_slice(value);
    }
    name.extend_from_slice(&storage);
    let mut head = vec![0; 54];
    head[0..2].copy_from_slice(&1u16.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    let mut os2 = vec![0; 78];
    os2[4..6].copy_from_slice(&400u16.to_be_bytes());
    os2[62..64].copy_from_slice(&0x0040u16.to_be_bytes());
    let tables: [(&[u8; 4], Vec<u8>); 3] = [(b"OS/2", os2), (b"head", head), (b"name", name)];
    let mut data = Vec::new();
    data.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    data.extend_from_slice(&3u16.to_be_bytes());
    data.extend_from_slice(&[0; 6]);
    let mut offset = 12 + 3 * 16;
    for (tag, table) in &tables {
        data.extend_from_slice(*tag);
        data.extend_from_slice(&0u32.to_be_bytes());
        data.extend_from_slice(&(offset as u32).to_be_bytes());
        data.extend_from_slice(&(table.len() as u32).to_be_bytes());
        offset += table.len().next_multiple_of(4);
    }
    for (_, table) in &tables {
        data.extend_from_slice(table);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    data
}

#[test]
fn every_outcome_is_one_json_object_with_a_matching_exit_status() {
    let directory = temporary("outcomes");
    let version = ok(&directory.join("store"), &["version"]);
    assert_eq!(version["version"], env!("CARGO_PKG_VERSION"));
    assert!(version["configVersion"].is_u64());
    let error = refused(Path::new("relative/store"), &["status"]);
    assert_eq!(error["kind"], "refused");
    usage(&["no-such-command"]);
    usage(&["select", "bold"]);
    usage(&["config", "guard", "100000"]);
    usage(&["guard", "--seconds", "5", "--pid", "1", "--boot"]);
    usage(&[]);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn the_forms_that_earlier_hooks_and_daemons_run_are_still_understood() {
    let directory = temporary("compatible");
    let store = directory.join("store");
    let store = store.to_str().unwrap();
    // Each is parsed; what it does then depends on root, which the tests do not have.
    for arguments in [
        vec!["boot", "--package", "dev.nercone.typefacedroplet", "--store", store],
        vec!["cleanup", "--package", "dev.nercone.typefacedroplet", "--store", store],
        // A guard of a valid length would run; one too long is refused after it is parsed.
        vec!["--store", store, "guard", "--seconds", "86400", "--boot"],
        vec!["guard", "--store", store, "--seconds", "86400", "--after", "123"],
        vec!["guard", "--seconds", "86400", "--pid", "1", "--store", store],
        vec!["status", "--store", store],
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_typeface-droplet"));
        command.args(&arguments);
        let run = run_command(command);
        assert_ne!(run.status, 2, "{arguments:?}: {}", run.output);
        assert_ne!(run.output["error"]["kind"], "usage", "{arguments:?}");
    }
    let refused = run(Path::new(store), &["--package", "a;reboot", "boot"]);
    assert_eq!(refused.output["ok"], false, "a hook never carries anything but a package name");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn fonts_are_imported_once_chosen_named_and_removed_only_when_unused() {
    let directory = temporary("library");
    let store = directory.join("store");
    let file = directory.join("Sample.ttf");
    fs::write(&file, synthetic_font("Sample Sans")).unwrap();
    let file = file.to_str().unwrap();

    let imported = ok(&store, &["library", "import", file, "--name", "Sample"]);
    assert_eq!(imported["known"], false);
    let id = imported["font"]["id"].as_str().unwrap().to_string();
    assert_eq!(id.len(), 64);
    assert_eq!(imported["font"]["origin"], "imported");
    assert_eq!(ok(&store, &["library", "import", file])["known"], true, "the same content is imported once");
    assert_eq!(ok(&store, &["library", "list"]).as_array().unwrap().len(), 1);

    let chosen = ok(&store, &["select", "serif", &id]);
    assert_eq!(chosen["selection"]["serif"], id.as_str());
    assert!(chosen["config"]["roles"].as_array().unwrap().iter().any(|role| role["name"] == "serif"));
    assert_eq!(chosen["pending"], false, "nothing is applied, so nothing is pending");

    let named = ok(&store, &["library", "rename", &id, "Body"]);
    assert_eq!(named["settings"]["names"][&id], "Body");
    let unnamed = ok(&store, &["library", "rename", &id]);
    assert!(unnamed["settings"]["names"].get(&id).is_none());

    assert_eq!(refused(&store, &["library", "remove", &id])["kind"], "refused", "a font a role uses stays");
    ok(&store, &["select", "serif"]);
    let removed = ok(&store, &["library", "remove", &id]);
    assert!(removed["fonts"].as_array().unwrap().is_empty());

    let not_a_font = directory.join("notes.txt");
    fs::write(&not_a_font, "not a font").unwrap();
    assert_eq!(run(&store, &["library", "import", not_a_font.to_str().unwrap()]).status, 1);
    assert!(ok(&store, &["library", "list"]).as_array().unwrap().is_empty());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn exported_fonts_are_copies_with_their_content() {
    let directory = temporary("export");
    let store = directory.join("store");
    let file = directory.join("Sample.ttf");
    let data = synthetic_font("Sample Sans");
    fs::write(&file, &data).unwrap();
    let id = ok(&store, &["library", "import", file.to_str().unwrap()])["font"]["id"].as_str().unwrap().to_string();
    let cache = directory.join("cache");
    fs::create_dir(&cache).unwrap();
    let exported = ok(&store, &["library", "export", &id, "--to", cache.to_str().unwrap()]);
    let path = PathBuf::from(exported["path"].as_str().unwrap());
    assert!(path.starts_with(&cache));
    assert_eq!(fs::read(&path).unwrap(), data);
    assert_eq!(refused(&store, &["library", "export", &"0".repeat(64), "--to", cache.to_str().unwrap()])["kind"], "refused");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn the_configuration_is_edited_by_its_parts() {
    let directory = temporary("config");
    let store = directory.join("store");
    let file = directory.join("Sample.ttf");
    fs::write(&file, synthetic_font("Sample Sans")).unwrap();
    let id = ok(&store, &["library", "import", file.to_str().unwrap()])["font"]["id"].as_str().unwrap().to_string();

    let role = format!(r#"{{"name": "body", "faces": [{{"font": "{id}"}}]}}"#);
    let edited = ok(&store, &["config", "role", "set", "body", &role]);
    assert_eq!(edited["settings"]["customized"], true);
    let first = r#"{"match": {"family": "sans-serif"}, "replace": "body"}"#;
    let second = r#"{"match": {"family": "serif"}, "replace": "body"}"#;
    ok(&store, &["config", "rule", "add", first]);
    let added = ok(&store, &["config", "rule", "add", second, "--at", "0"]);
    assert_eq!(added["config"]["rules"][0]["match"]["family"], "serif");
    let moved = ok(&store, &["config", "rule", "move", second, "--by", "1"]);
    assert_eq!(moved["config"]["rules"][1]["match"]["family"], "serif");
    refused(&store, &["config", "rule", "move", second, "--by", "1"]);
    refused(&store, &["config", "rule", "remove", r#"{"match": {"family": "nothing"}, "replace": "body"}"#]);
    refused(&store, &["config", "rule", "add", r#"{"match": {"family": "x"}, "replace": "no such role"}"#]);
    refused(&store, &["config", "rule", "add", "not json"]);

    let assigned = ok(&store, &["config", "assign", "monospace", "--font", &id]);
    assert_eq!(assigned["config"]["rules"][0]["match"]["family"], "monospace");

    let options = ok(&store, &["config", "component", "add", "com.example/.Provider"]);
    assert!(options["config"]["components"].as_array().unwrap().iter().any(|component| component == "com.example/.Provider"));
    let again = ok(&store, &["config", "component", "add", "com.example/.Provider"]);
    assert_eq!(again["config"]["components"], options["config"]["components"], "added once");
    ok(&store, &["config", "component", "remove", "com.example/.Provider"]);
    assert_eq!(ok(&store, &["config", "guard", "0"])["config"]["guardSeconds"], 0);
    assert_eq!(ok(&store, &["config", "unknown-versions", "on"])["config"]["allowUnknownVersions"], true);

    let shown = ok(&store, &["config", "show"]);
    let exported = directory.join("exported.json");
    fs::write(&exported, shown.to_string()).unwrap();
    assert_eq!(ok(&store, &["validate", exported.to_str().unwrap()])["problems"], serde_json::json!([]));
    ok(&store, &["config", "role", "remove", "body"]);
    let reset = ok(&store, &["config", "reset"]);
    assert_eq!(reset["settings"]["customized"], false);
    let imported = ok(&store, &["config", "import", exported.to_str().unwrap()]);
    assert_eq!(imported["config"]["rules"], shown["rules"]);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn settings_are_stored_as_set() {
    let directory = temporary("settings");
    let store = directory.join("store");
    let settings = ok(&store, &["settings", "show"]);
    assert_eq!(settings["bootHook"], true);
    assert_eq!(settings["applyAfterBoot"], true);
    let changed = ok(&store, &["settings", "set", "apply-after-boot", "off"]);
    assert_eq!(changed["settings"]["applyAfterBoot"], false);
    assert_eq!(ok(&store, &["settings", "show"])["applyAfterBoot"], false);
    usage(&["--store", store.to_str().unwrap(), "settings", "set", "apply-after-boot", "maybe"]);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn an_earlier_version_is_migrated_once() {
    let directory = temporary("migrate");
    let store = directory.join("store");
    let legacy = directory.join("files");
    fs::create_dir_all(legacy.join("fonts")).unwrap();
    let data = synthetic_font("Old Sans");
    let id: String = {
        use sha2::{Digest, Sha256};
        Sha256::digest(&data).iter().map(|byte| format!("{byte:02x}")).collect()
    };
    fs::write(legacy.join("fonts").join(format!("{id}.ttf")), &data).unwrap();
    fs::write(legacy.join("fonts").join("unrelated.txt"), "").unwrap();
    fs::write(legacy.join("library.json"), format!(r#"[{{"id": "{id}", "name": "Old Name"}}]"#)).unwrap();
    fs::write(legacy.join("legacy-settings.json"), r#"{"bootHook": false, "applyAfterBoot": false, "applied": false, "customized": false, "names": {}}"#)
        .unwrap();

    let migrated = ok(&store, &["migrate", legacy.to_str().unwrap()]);
    assert_eq!(migrated["migrated"], true);
    assert_eq!(migrated["imported"], 1);
    let fonts = ok(&store, &["library", "list"]);
    assert_eq!(fonts[0]["id"], id.as_str());
    assert_eq!(fonts[0]["name"], "Old Name");
    let settings = ok(&store, &["settings", "show"]);
    assert_eq!(settings["bootHook"], false);
    assert_eq!(settings["applyAfterBoot"], false);
    assert_eq!(ok(&store, &["migrate", legacy.to_str().unwrap()])["migrated"], false, "a second run changes nothing");

    let unreadable = directory.join("unreadable");
    fs::create_dir(&unreadable).unwrap();
    fs::write(unreadable.join("legacy-settings.json"), "{").unwrap();
    let fresh = directory.join("fresh");
    refused(&fresh, &["migrate", unreadable.to_str().unwrap()]);
    fs::remove_dir_all(directory).unwrap();
}
