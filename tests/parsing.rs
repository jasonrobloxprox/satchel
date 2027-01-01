use satchel_core::{json, managers, parse, Mgr, Pkg, Verb};

/// Pads by terminal cell like WinGet: `w` marks how many characters in the text are double width.
fn pad(s: &str, wide: usize, to: usize) -> String { format!("{s}{}", " ".repeat(to - s.chars().count() - wide)) }

#[test]
fn list_with_blank_columns_spaced_ids_and_footer() {
    let t = "\r   - \r   \\ \r\
Name                      Id                                           Version Available Source\r\n\
----------------------------------------------------------------------------------------------\r\n\
AMD Software              ARP\\Machine\\X64\\AMD Catalyst Install Manager 26.12.1\r\n\
Chocolatey (Install Only) Chocolatey.Chocolatey                        2.7.1.0 2.8.0.0   winget\r\n\
Blender                   BlenderFoundation.Blender                    5.3.1             winget\r\n\
2 upgrades available.\r\n\
1 package(s) have version numbers that cannot be determined. Use --include-unknown to see all results.\r\n";
    let v = parse::winget(t, true);
    assert_eq!(v.len(), 3, "{v:#?}");
    assert_eq!(v[0].id, r"ARP\Machine\X64\AMD Catalyst Install Manager");
    assert_eq!((v[0].available.as_str(), v[0].source.as_str()), ("", ""));
    assert_eq!((v[1].version.as_str(), v[1].available.as_str(), v[1].source.as_str()), ("2.7.1.0", "2.8.0.0", "winget"));
    assert_eq!((v[2].available.as_str(), v[2].source.as_str()), ("", "winget"));
}

#[test]
fn list_with_no_updates_has_four_columns() {
    let t = "Name    Id              Version Source\n--------------------------------------\n7-Zip   7zip.7zip       26.07   winget\nLocal   ARP\\User\\Local  1.0\n";
    let v = parse::winget(t, true);
    assert_eq!((v[0].source.as_str(), v[0].available.as_str()), ("winget", ""));
    assert_eq!(v[1].source, "");
}

#[test]
fn four_columns_can_also_be_versions() {
    let t = "Name  Id        Version Available\n---------------------------------\n7-Zip 7zip.7zip 25.0    26.07\n";
    assert_eq!(parse::winget(t, true)[0].available, "26.07");
}

#[test]
fn translated_headers_with_spaces() {
    let mut t = format!("{}{}{}{}Source\n{}\n", pad("Nom", 0, 9), pad("ID d’application", 0, 18), pad("Version", 0, 9), pad("Version disponible", 0, 19), "-".repeat(61));
    t += &format!("{}{}{}{}winget\n", pad("7-Zip", 0, 9), pad("7zip.7zip", 0, 18), pad("25.01", 0, 9), pad("26.07", 0, 19));
    t += &format!("{}{}1.0\n", pad("Éditeur", 0, 9), pad("Editeur.Test", 0, 18));
    t += &format!("{}{}{}winget\n2 mises à niveau disponibles.\n", pad("Blender", 0, 9), pad("Blender.Blender", 0, 18), pad("5.3.1", 0, 28));
    let v = parse::winget(&t, true);
    assert_eq!(v.len(), 3, "{v:#?}");
    assert_eq!((v[0].id.as_str(), v[0].version.as_str(), v[0].available.as_str(), v[0].source.as_str()), ("7zip.7zip", "25.01", "26.07", "winget"));
    assert!(v.iter().all(|p| !p.name.contains("mises")));
}

#[test]
fn chinese_headers_and_names() {
    // Double-width characters take two cells, so columns only line up when counted in cells.
    let mut t = format!("{}{}{}{}{}\n{}\n", pad("名称", 2, 16), pad("ID", 0, 22), pad("版本", 2, 10), pad("可用", 2, 10), "源", "-".repeat(64));
    t += &format!("{}{}{}{}{}\n", pad("微信", 2, 16), pad("Tencent.WeChat", 0, 22), pad("4.0.1", 0, 10), pad("4.1.0", 0, 10), "winget");
    t += &format!("{}{}{}\n", pad("腾讯QQ", 2, 16), pad("ARP\\Machine\\X86\\QQ", 0, 22), "9.9");
    t += "1 个升级可用。\n";
    let v = parse::winget(&t, true);
    assert_eq!(v.len(), 2, "{v:#?}");
    assert_eq!((v[0].name.as_str(), v[0].id.as_str(), v[0].available.as_str(), v[0].source.as_str()), ("微信", "Tencent.WeChat", "4.1.0", "winget"));
    assert_eq!(v[1].name, "腾讯QQ");
}

#[test]
fn row_survives_when_width_of_a_character_is_disputed() {
    // One cell further right than expected, as happens with unusual symbols.
    let t = "Name       Id            Version Source\n---------------------------------------\nPlain      Some.Plain    1.0     winget\nStar★      Some.Star     2.0     winget\nOdd★★       Some.Odd      3.0     winget\n";
    let v = parse::winget(t, true);
    assert_eq!(v.len(), 3, "{v:#?}");
    assert_eq!((v[2].name.as_str(), v[2].id.as_str(), v[2].version.as_str()), ("Odd★★", "Some.Odd", "3.0"));
}

#[test]
fn search_with_and_without_match_column() {
    let t = "Name    Id               Version    Match\n-----------------------------------------------\n7-Zip   7zip.7zip        26.07      Moniker: 7zip\nNanaZip M2Team.NanaZip   7.0.1935.0 Tag: 7zip\n<additional entries truncated due to result limit>\n";
    let v = parse::winget(t, false);
    assert_eq!(v.len(), 2);
    assert_eq!((v[1].version.as_str(), v[1].source.as_str(), v[1].available.as_str()), ("7.0.1935.0", "winget", ""));
    let t = "Name  Id        Version\n-----------------------\n7-Zip 7zip.7zip 26.07\n";
    assert_eq!(parse::winget(t, false)[0].version, "26.07");
}

#[test]
fn nonsense_is_not_a_table() {
    for t in ["", "No package found matching input criteria.\r\n", "----------------\n", "\n-----------\n\n", "\u{0}\u{1b}[31m", "a\n-----------\nb"] {
        assert!(parse::winget(t, true).is_empty(), "{t:?}");
    }
}

#[test]
fn ten_thousand_rows_are_quick() {
    let mut t = String::from("Name            Id                   Version Available Source\n-------------------------------------------------------------\n");
    for i in 0..10_000 { t += &format!("App {i:<12}Vendor.App{i:<11}1.0     1.1       winget\n") }
    let s = std::time::Instant::now();
    assert_eq!(parse::winget(&t, true).len(), 10_000);
    assert!(s.elapsed().as_secs() < 5, "{:?}", s.elapsed());
}

#[test]
fn chocolatey_lines() {
    let v = parse::choco("chocolatey|2.7.1\r\nKB2919355|1.0.20160915\r\nWarning: something | odd\r\n3 packages installed.\r\n");
    assert_eq!(v.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["chocolatey", "KB2919355"]);
    let v = parse::choco("chocolatey|2.7.1|2.8.0|false\r\nheld|1.0|2.0|true\r\nsame|1.0|1.0|false\r\n");
    assert_eq!(v.iter().map(|p| p.available.as_str()).collect::<Vec<_>>(), ["2.8.0", "", ""]);
}

#[test]
fn progress() {
    assert_eq!(parse::percent("\r  ██████▒▒▒▒  1.50 MB / 3.00 MB"), Some(50));
    assert_eq!(parse::percent("\r ██▒ 1,0 MB / 2,0 MB\r"), Some(50));
    assert_eq!(parse::percent("Progress: 42% - Saving"), Some(42));
    assert_eq!(parse::percent("Downloading https://example.com/a/b"), None);
    assert_eq!(parse::percent(""), None);
}

#[test]
fn readable_log() {
    assert_eq!(parse::readable("   - \r   \\ \rFound 7-Zip\r\n\r\n\r\n ██▒▒ 1 MB / 2 MB\r\nDone\r\n"), "Found 7-Zip\r\n\r\nDone\r\n");
}

#[test]
fn hostile_ids_and_queries() {
    for bad in ["", "-force", "/x", "a\"b", "a\nb", "a\0b", "Some.Trunc…"] { assert!(!parse::valid_id(Mgr::Winget, bad), "{bad:?}") }
    for bad in ["a b", "a&calc", "a;b", "a|b", "$(x)", "..\\x", "a/b", "é", "--source"] { assert!(!parse::valid_id(Mgr::Choco, bad), "{bad:?}") }
    for good in [r"ARP\Machine\X64\AMD Catalyst Install Manager", "Notepad++.Notepad++", "微信.App"] { assert!(parse::valid_id(Mgr::Winget, good)) }
    assert!(parse::valid_id(Mgr::Choco, "notepadplusplus.install"));
    assert_eq!(parse::clean_query("  --source \"evil\"\n "), "source evil");
    assert_eq!(parse::clean_query("微信 & calc"), "微信 & calc");
}

#[test]
fn commands_ask_for_exactly_one_package() {
    let p = Pkg { mgr: Mgr::Winget, name: "x".into(), id: "A.B".into(), version: "1".into(), available: String::new(), source: "winget".into() };
    for v in [Verb::Install, Verb::Update, Verb::Uninstall] {
        let a = managers::winget_args(v, &p);
        assert!(a.windows(2).any(|w| w == ["--id", "A.B"]) && a.contains(&"--exact"));
    }
    assert!(!managers::winget_args(Verb::Uninstall, &p).contains(&"--accept-package-agreements"));
}

#[test]
fn json_values() {
    let j = json::parse("\u{feff}{\"version\":\"1.2\",\"n\":-1.5e3,\"a\":[1,{\"b\":null}],\"hold\":true,\"d\":\"\\u5fae\\\"\\ud83d\\ude00é\"}").unwrap();
    assert_eq!(j.str("version"), Some("1.2"));
    assert_eq!(j.str("d"), Some("微\"😀é"));
    for bad in ["", "{", "{\"a\":", "[1,", "\"\\u12", "{\"a\" 1}", &"[".repeat(5000)] { assert!(json::parse(bad).is_none()) }
}

#[test]
fn scoop_from_disk() {
    let root = std::env::temp_dir().join(format!("satchel-test-{}", std::process::id()));
    let w = |p: &str, s: &str| { let f = root.join(p); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, s).unwrap() };
    for (n, inst, hold) in [("old", "1.0", "false"), ("held", "1.0", "true"), ("new", "2.0", "false")] {
        w(&format!("apps/{n}/current/manifest.json"), &format!("{{\"version\":\"{inst}\"}}"));
        w(&format!("apps/{n}/current/install.json"), &format!("{{\"bucket\":\"main\",\"hold\":{hold}}}"));
        w(&format!("buckets/main/bucket/{n}.json"), "{\"version\":\"2.0\"}");
    }
    w("buckets/main/bucket/broken.json", "{oops");
    let mut v = managers::scoop_installed(&root);
    v.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(v.iter().map(|p| (p.id.as_str(), p.available.as_str())).collect::<Vec<_>>(), [("held", ""), ("new", ""), ("old", "2.0")]);
    assert_eq!(managers::scoop_search(&root, "OL").len(), 1);
    assert!(managers::scoop_search(&root, "broken").is_empty());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn terminal_signals_give_progress_in_any_language() {
    // From WinGet 1.30 in a terminal.
    assert_eq!(parse::percent("\r  \u{1b}]9;4;1;88\u{1b}\\\u{1b}[38;2;0;120;212m███▍   \u{1b}[m  52.4 MB / 59.4 MB"), Some(88));
    assert_eq!(parse::percent("██  59.4 MB / 59.4 MB\u{1b}]9;4;0;0\u{1b}\\\r\n"), None);
    assert_eq!(parse::percent("https://x.test/a.exe\u{1b}]9;4;3;0\u{1b}\\\r\n   - "), None);
    assert_eq!(parse::readable("\u{1b}[2J\u{1b}]0;C:\\winget.exe\u{7}\u{1b}[?25lFound \u{1b}[96mjq\u{1b}[m\r\n"), "Found jq\r\n");
    for back in ["\r     \r", "\u{1b}[2;1H", "\u{1b}[G", "\u{8}\u{8}\u{8}\u{8}\u{8}"] { assert_eq!(parse::readable(&format!("   - {back}No package\r\n")), "No package\r\n", "{back:?}") }
}
