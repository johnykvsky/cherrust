//! Builds a large document and times the core operations.
//! cargo run --release --example bench -- /tmp/big.crb
use cherrust::core::doc::{Doc, Kind, ROOT};
use cherrust::core::search;
use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("path");
    let path = std::path::Path::new(&path);
    let mut d = Doc::create(path).unwrap();
    let body = "the quick brown fox jumps over the lazy dog 0123456789\n".repeat(190);
    let mut parent = ROOT;
    let mut last = ROOT;
    for i in 0..5000 {
        if i % 50 == 0 {
            parent = d.add_child(ROOT, &format!("group {i}"), Kind::Text);
            continue;
        }
        last = d.add_child(parent, &format!("note {i}"), Kind::Text);
        d.set_body(last, body.clone());
    }
    d.set_body(last, format!("{body}needle"));
    d.save(0, false).unwrap();
    println!(
        "file: {} MB",
        std::fs::metadata(path).unwrap().len() / 1_000_000
    );

    let time =
        |what: &str, t: Instant| println!("{what}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    let t = Instant::now();
    let mut d = Doc::open(path).unwrap();
    time("open (tree only)", t);
    let t = Instant::now();
    d.body(last).unwrap();
    time("load one node", t);
    let t = Instant::now();
    d.set_body(last, "changed needle".into());
    d.save(0, false).unwrap();
    time("save one node", t);
    let mut d = Doc::open(path).unwrap();
    d.body(last).unwrap();
    d.set_body(last, "changed again needle".into());
    let t = Instant::now();
    d.save(3, false).unwrap();
    time("first save of a session, with backup", t);
    let t = Instant::now();
    d.move_up(last);
    d.save(0, false).unwrap();
    time("save after a tree move", t);
    for (name, case_sensitive) in [
        ("search all, case sensitive", true),
        ("search all, ignore case", false),
    ] {
        let re = search::build(
            "needle",
            search::Options {
                case_sensitive,
                ..Default::default()
            },
        )
        .unwrap();
        let t = Instant::now();
        assert_eq!(search::all_nodes(&d, &re, 500).unwrap().len(), 1);
        time(name, t);
    }
}
