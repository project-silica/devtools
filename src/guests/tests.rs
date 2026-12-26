use super::{Content, Ends, Package, Service, Test, Tests, declared, fill};
use crate::json::Json;
use std::path::{Path, PathBuf};

const SAYS: &str = r#""lines":["the guest says so"]"#;

fn package(name: &str, guests: &str) -> Package {
    let Some(Json::Map(guests)) = Json::parse(&format!("{{{guests}}}")) else {
        panic!("no table: {guests}");
    };
    Package {
        repo: "system".into(),
        name: name.into(),
        dir: PathBuf::from(format!("/ws/system/{name}")),
        place: format!("system/{name}"),
        programs: vec![name.into()],
        examples: ["disk", "twin"]
            .iter()
            .filter(|n| **n == name)
            .map(|_| "load".into())
            .collect(),
        service: Some(Service {
            start: format!("check:{name}"),
            ..Service::default()
        }),
        checks: vec![name.into()],
        guests,
        ..Package::default()
    }
}

fn read(guests: &str) -> Result<Vec<Test>, Vec<String>> {
    declared(&[package("init", ""), package("disk", guests), package("other", "")])
}

fn refused(guests: &str, why: &str) {
    let faults = read(guests).unwrap_err();
    let place = faults.iter().all(|f| f.starts_with("system/disk/Cargo.toml: "));
    assert!(
        place && faults.iter().any(|f| f.contains(why)),
        "{why:?} in {faults:#?}"
    );
}

fn one(own: &str) -> String {
    format!(r#""t":{{{SAYS},{own}}}"#)
}

#[test]
fn a_test_is_read_whole() {
    let tests = read(
        r#""full":{"checks":["disk"],"words":["disk.hold=1"],"machine":["disk {gpt}"],"smp":4,"timeout":90,
        "disks":{"gpt":"partitions 4, 4 zeros at 528, in memory"},"files":{"net.config":"{crate}/net"},
        "tests":["disk.read","disk.write"],"lines":["one line",{"line":"another {#}","times":2}],
        "alarms":[{"line":"ERROR: disk: {}","times":"1.."}],"order":[{"line":"first {}","times":"..3"}],
        "never":["is not driven"],"until":"it is over","on":[["ready for {name}","device_del {gpt}"]],
        "arch":["amd64","riscv64"],"nightly":true,"alone":true,"also_for":["other"],"needs_host":["kvm"]}"#,
    )
    .unwrap();
    let [test] = &tests[..] else { panic!("{tests:?}") };
    let [boot] = &test.boots[..] else { panic!("{tests:?}") };
    assert_eq!(
        (test.name.as_str(), test.package.as_str(), test.repo.as_str()),
        ("full", "disk", "system")
    );
    assert_eq!((test.nightly, test.alone, test.program.is_none()), (true, true, true));
    assert_eq!((boot.root.as_str(), boot.smp, boot.timeout), ("init", 4, 90));
    assert_eq!(boot.tests, Tests::Named(vec!["disk.read".into(), "disk.write".into()]));
    let times = |says: &[super::Say]| says.iter().map(|s| (s.least, s.most)).collect::<Vec<_>>();
    assert_eq!(times(&boot.lines), [(1, 1), (2, 2)]);
    assert_eq!(
        (times(&boot.alarms), times(&boot.order)),
        (vec![(1, usize::MAX)], vec![(0, 3)])
    );
    assert!(matches!(&boot.ends, Ends::Until(line) if line.said == "it is over"));
    let [disk] = &test.disks[..] else { panic!("{tests:?}") };
    assert_eq!((&disk.content, disk.in_memory), (&Content::Partitions(4), true));
    assert_eq!(disk.zeros, [(4, 528)]);
}

#[test]
fn what_is_left_out_has_its_usual_value() {
    let tests = read(&format!(r#""t":{{{SAYS}}}"#)).unwrap();
    let boot = &tests[0].boots[0];
    assert_eq!(
        (tests[0].arch.as_slice(), boot.ends.clone()),
        (&["amd64".to_string()][..], Ends::InOrder)
    );
    assert_eq!(
        (boot.root.as_str(), boot.smp, boot.timeout, boot.epoch),
        ("init", 2, 60, 0)
    );
}

#[test]
fn a_mistake_in_a_key_is_refused_by_its_name() {
    refused(&one(r#""tets":["a"]"#), "t: no key is named \"tets\"");
    refused(r#""t":["a"]"#, "a guest test is a table");
    refused(&one(r#""smp":"2""#), "smp wants a whole number");
    refused(&one(r#""smp":-1"#), "smp wants a whole number");
    refused(&one(r#""smp":0"#), "at least 1");
    refused(&one(r#""alone":1"#), "alone wants true or false");
    refused(&one(r#""checks":"disk""#), "checks wants a list of texts");
    refused(&one(r#""on":[["a line"]]"#), "on wants a list of [line, answer]");
    refused(&one(r#""order":[{"line":"a line"}]"#), "order wants a list of lines");
    refused(
        &one(r#""order":[{"line":"a line","times":"3..1"}]"#),
        "order wants a list of lines",
    );
    refused(&one(r#""each":{"a":{"tets":1}}"#), "t.each.a: no key is named \"tets\"");
    refused(&one(r#""each":{"a":{"each":{}}}"#), "each belongs to the whole test");
    refused(
        &one(r#""program":"load","boot":{"a":{"nightly":true}}"#),
        "nightly belongs to the whole test",
    );
    refused(&one(r#""each":{}"#), "each names no test");
}

#[test]
fn a_mistake_in_a_value_is_refused_by_what_it_says() {
    refused(&one(r#""never":["{x-y} is no name"]"#), "{x-y} is no hole");
    refused(&one(r#""ends":"badly""#), "ends is \"badly\"");
    refused(
        &one(r#""ends":"refused","until":"the line""#),
        "until is an ending of its own",
    );
    refused(&one(r#""tests":["a","b","a"]"#), "tests names a twice");
    refused(&one(r#""tests":["a b"]"#), "\"a b\" cannot be a test's name");
    refused(&one(r#""tests":"8 of them""#), "announces no count");
    refused(&one(r#""arch":["x86"]"#), "no machine is named x86");
    refused(&one(r#""disks":{"d":"data"}"#), "the disk d is \"data\"");
    refused(&one(r#""disks":{"d":"data 0"}"#), "the disk d is \"data 0\"");
    refused(
        &one(r#""disks":{"d":"empty 4, zeros"}"#),
        "the disk d is \"empty 4, zeros\"",
    );
    refused(&one(r#""disks":{"image":"empty 4"}"#), "cannot be a disk's name");
    refused(
        &one(r#""machine":["disk {scratch}"]"#),
        "nothing here is named {scratch}",
    );
    refused(
        &one(r#""on":[["a line","device_del {gone}"]]"#),
        "nothing here is named {gone}",
    );
    refused(&format!(r#""T t":{{{SAYS}}}"#), "a test's name is of small letters");
}

#[test]
fn what_a_test_starts_must_be_there() {
    refused(&one(r#""root":"rootest""#), "no program is named rootest (root)");
    refused(&one(r#""root":"other","checks":["disk"]"#), "the root task is other");
    refused(&one(r#""checks":["disc"]"#), "no service starts at check:disc");
    refused(
        &one(r#""drivers":["pci 1af4:1042 rogue"]"#),
        "ends with no program's name",
    );
    refused(&one(r#""also_for":["kernel"]"#), "no crate is named kernel");
    refused(
        &one(r#""program":"laod","tests":["a"],"boot":{"b":{}}"#),
        "the program laod is missing: disk has no system/disk/examples/laod.rs",
    );
    refused(&one(r#""program":"load","tests":["a"]"#), "a program boots something");
    refused(&one(r#""boot":{"b":{}}"#), "boot is for a test with a program");
}

#[test]
fn a_test_that_looks_for_nothing_is_refused() {
    refused(r#""t":{"checks":["disk"]}"#, "looks for nothing");
    refused(r#""t":{"ends":"refused"}"#, "looks for nothing");
    refused(r#""t":{"never":["is not driven"]}"#, "looks for nothing");
    refused(
        r#""t":{"program":"load","boot":{"a":{"lines":["a line"]}}}"#,
        "looks for nothing: name the tests its program must pass",
    );
    refused(
        r#""t":{"program":"load","tests":["a"],"boot":{"b":{}}}"#,
        "boot.b: looks for nothing",
    );
}

#[test]
fn two_tests_of_one_name_are_refused_wherever_they_are() {
    let test = format!(r#""t":{{{SAYS}}}"#);
    let faults = declared(&[package("init", &test), package("disk", ""), package("other", &test)]).unwrap_err();
    assert_eq!(
        faults,
        ["system/other/Cargo.toml: t: init declares a test of this name too"]
    );
    let each = format!(r#""a":{{{SAYS},"each":{{"t":{{}},"u":{{}}}}}},{test}"#);
    refused(&each, "t: disk declares a test of this name too");
}

#[test]
fn each_fault_is_told_and_none_hides_another() {
    let faults = read(r#""a":{"tets":1},"b":{"lines":["one"]},"c":{"lines":["the line"],"root":"x"}"#).unwrap_err();
    assert_eq!(faults.len(), 3, "{faults:#?}");
}

#[test]
fn variants_add_to_what_they_share() {
    let tests = read(
        r#""nic":{"checks":["disk"],"words":["fault={each}"],"machine":["net user"],"tests":["a"],"smp":4,
        "each":{"nic_one":{"machine":["nic e1000e"],"tests":["b"]},"nic_two":{"smp":8,"nightly":true}}}"#,
    )
    .unwrap();
    let [one, two] = &tests[..] else { panic!("{tests:?}") };
    assert_eq!((one.name.as_str(), two.name.as_str()), ("nic_one", "nic_two"));
    assert_eq!(one.boots[0].machine, ["net user", "nic e1000e"]);
    assert_eq!(one.boots[0].tests, Tests::Named(vec!["a".into(), "b".into()]));
    assert_eq!(two.boots[0].words, ["fault=nic_two"]);
    assert_eq!(
        (one.boots[0].smp, two.boots[0].smp, one.nightly, two.nightly),
        (4, 8, false, true)
    );
}

#[test]
fn a_programs_guests_share_the_machine_and_keep_its_disks() {
    let tests = read(
        r#""fs":{"program":"load","tests":["fs.kept"],"disks":{"data":"data 64"},"machine":["disk {data}"],
        "boot":{"cut":{"until":"committed 450"},"again":{"tests":["a"],"machine":["net user:{port}-80"]}}}"#,
    )
    .unwrap();
    let test = &tests[0];
    assert_eq!(
        (test.tests.as_slice(), test.disks.len()),
        (&["fs.kept".to_string()][..], 1)
    );
    assert_eq!(test.boots[0].tests, Tests::Named(vec![]));
    assert_eq!(test.boots[1].machine, ["disk {data}", "net user:{port}-80"]);
    assert!(test.boots.iter().all(|b| b.disks.is_empty()));
}

#[test]
fn names_in_a_text_are_filled_and_other_braces_stay() {
    let value = |name: &str| (name == "disk").then(|| "/d".to_string());
    assert_eq!(
        fill("disk {disk},{}{ {\"a\"} {disk}", &value),
        Ok("disk /d,{}{ {\"a\"} /d".into())
    );
    assert!(fill("disk {disc}", &value).unwrap_err().contains("{disc}"));
}

#[test]
fn lines_that_need_not_come_are_nothing_to_look_for() {
    for times in ["0", "\"..3\"", "\"0..\""] {
        let own = format!(r#""t":{{"lines":[{{"line":"a line","times":{times}}}]}}"#);
        refused(&own, "looks for nothing");
    }
    read(r#""t":{"lines":[{"line":"a line","times":"..3"}],"order":["another line"]}"#).unwrap();
}

#[test]
fn a_program_is_named_once_in_its_repository() {
    let own = one(r#""program":"load","boot":{"b":{}},"tests":["a"]"#);
    let twin = |repo: &str| Package {
        repo: repo.into(),
        ..package("twin", "")
    };
    declared(&[package("init", ""), package("disk", &own), twin("kernel")]).unwrap();
    let faults = declared(&[package("init", ""), package("disk", &own), twin("system")]).unwrap_err();
    assert!(
        faults[0].contains("t: twin has a program load too, and cargo builds both at one place"),
        "{faults:?}"
    );
}

#[test]
fn a_check_may_start_a_service_that_only_the_image_has() {
    let own = |start: &str| {
        one(&format!(
            r#""services":["guestcheck program=disk memory=22 start=check:{start}"],"checks":["guest"]"#
        ))
    };
    read(&own("guest")).unwrap();
    refused(&own("other"), "no service starts at check:guest");
}

#[test]
fn what_a_crate_is_built_from_is_apart_from_what_its_tests_use() {
    let json = Json::parse(
        r#"{"name":"disk","manifest_path":"/ws/system/disk/Cargo.toml","targets":[],"dependencies":[
        {"name":"a","kind":null,"path":"/ws/system/a"},{"name":"b","kind":"build","path":"/ws/idl/b"},
        {"name":"c","kind":"dev","path":"/ws/system/c"},{"name":"d","kind":null}],
        "metadata":{"silica":{"drivers":[],"guests":{}},"docs":{"rs":{}},"slica":{"guest":{}}}}"#,
    );
    let disk = Package::read("system", Path::new("/ws/system"), &json.unwrap()).unwrap();
    let at = |all: &[&str]| all.iter().map(PathBuf::from).collect::<Vec<_>>();
    assert_eq!(disk.uses, at(&["/ws/system/a", "/ws/idl/b"]));
    assert_eq!(disk.tests_use, at(&["/ws/system/c"]));
    assert_eq!((disk.place.as_str(), disk.bundle), ("system/disk", false));
    assert_eq!(disk.unread, ["guests", "slica"]);
}
