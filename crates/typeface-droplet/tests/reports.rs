//! Tests of what the engine prints for the application: the JSON shapes it reads.

use typeface_droplet::{DocumentKind, Engine, FamilyInfo, SystemDocument};

const API37_FALLBACK: &str = include_str!("../../fontxml/tests/fixtures/api37/font_fallback.xml");

#[test]
fn families_list_every_family_list_and_alias_in_document_order() {
    let source = "<familyset>\n<family name=\"sans-serif\"><font>Roboto.ttf</font></family>\n<family lang=\"ja\" variant=\"elegant\"><font>A.ttc</font><font>B.ttf</font></family>\n<alias name=\"arial\" to=\"sans-serif\"/>\n<other/>\n<family-list name=\"flex\"><family><font>F.ttf</font></family></family-list>\n</familyset>\n";
    let documents = vec![SystemDocument { kind: DocumentKind::FontFallbackXML, text: source.to_string(), label: None }];
    let families = FamilyInfo::list(documents, &[]).unwrap();
    let json = serde_json::to_value(&families).unwrap();
    assert_eq!(
        json,
        serde_json::json!([
            { "kind": "fontFallbackXML", "element": "family", "name": "sans-serif", "languages": [], "variant": null, "files": ["Roboto.ttf"], "to": null, "rule": null },
            { "kind": "fontFallbackXML", "element": "family", "name": null, "languages": ["ja"], "variant": "elegant", "files": ["A.ttc", "B.ttf"], "to": null, "rule": null },
            { "kind": "fontFallbackXML", "element": "alias", "name": "arial", "languages": [], "variant": null, "files": [], "to": "sans-serif", "rule": null },
            { "kind": "fontFallbackXML", "element": "family-list", "name": "flex", "languages": [], "variant": null, "files": ["F.ttf"], "to": null, "rule": null },
        ])
    );
    let real = FamilyInfo::list(vec![SystemDocument { kind: DocumentKind::FontFallbackXML, text: API37_FALLBACK.to_string(), label: None }], &[]).unwrap();
    assert!(real.iter().any(|family| family.name.as_deref() == Some("sans-serif")));
}

#[test]
fn families_of_a_document_that_does_not_parse_are_an_error() {
    let documents = vec![SystemDocument { kind: DocumentKind::FontsXML, text: "<familyset>".to_string(), label: None }];
    assert!(FamilyInfo::list(documents, &[]).is_err());
}

#[test]
fn served_fonts_are_the_installed_files_of_the_dump() {
    // The format of `cmd font dump`, as `FontService::paths` reads it.
    let dump = "Named Family List
  Named Family (sans-serif)
    Family
      style = FontStyle { weight=400, slant=0}, path = /system/fonts/Roboto-Regular.ttf, axes = 'wdth' 100.0, rev=3.015
      style = FontStyle { weight=400, slant=0}, path = /system/fonts/TypeFaceDroplet-ab.ttf, axes = 'wght' 400.0
Dump Fallback Families
  Fallback Family [3]: lang=\"ja\"
    style = FontStyle { weight=400, slant=0}, path = /system/fonts/TypeFaceDroplet-0c.ttc, fallback = serif
    style = FontStyle { weight=400, slant=0}, path = /product/fonts/TypeFaceDroplet-ab.ttf
";
    assert_eq!(Engine::served(dump), ["TypeFaceDroplet-0c.ttc", "TypeFaceDroplet-ab.ttf"]);
    assert!(Engine::served("").is_empty());
}

#[test]
fn families_tell_the_first_rule_that_matches_them() {
    use typeface_droplet::{Action, Matcher, Pattern, Rule};
    let rule = |matcher: Matcher| Rule { matcher, action: Action::Replace("role".to_string()) };
    let rules = [
        rule(Matcher::File(Pattern::new("Roboto-Regular"))),
        rule(Matcher::Family(Pattern::new("sans-serif"))),
        rule(Matcher::Family(Pattern::new("google-sans*"))),
        rule(Matcher::Family(Pattern::new("*"))),
    ];
    let source = "<familyset>\n<family name=\"sans-serif\"><font>Roboto-Regular.TTF</font></family>\n<family name=\"sans-serif-condensed\"><font>RobotoCondensed.ttf</font></family>\n<family name=\"google-sans-text\"><font>GoogleSansText.ttf</font></family>\n<family name=\"empty\"></family>\n<alias name=\"arial\" to=\"sans-serif\"/>\n</familyset>\n";
    let documents = vec![SystemDocument { kind: DocumentKind::FontFallbackXML, text: source.to_string(), label: None }];
    let families = FamilyInfo::list(documents, &rules).unwrap();
    let matched: Vec<(Option<&str>, Option<usize>)> = families.iter().map(|family| (family.name.as_deref(), family.rule)).collect();
    assert_eq!(
        matched,
        [
            // A file rule matches the name of a font file without its extension, in any case, and wins by coming first.
            (Some("sans-serif"), Some(0)),
            (Some("sans-serif-condensed"), Some(3)),
            (Some("google-sans-text"), Some(2)),
            // A family without fonts has nothing to replace, and an alias is no family.
            (Some("empty"), None),
            (Some("arial"), None),
        ]
    );
    let none = FamilyInfo::list(vec![SystemDocument { kind: DocumentKind::FontFallbackXML, text: source.to_string(), label: None }], &[]).unwrap();
    assert!(none.iter().all(|family| family.rule.is_none()));
}
