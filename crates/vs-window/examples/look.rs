//! Writes a picture of the window with made-up figures: look <file> [width height scale]. Raw dots, red green blue.

use vs_window::load::{Load, Meter};
use vs_window::view::{View, picture};
use vs_window::pages::{Ask, Deed, Field, Page};
use vs_window::{Answer, Glance, Guest, Kind, People, Person, Row, Value};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize, d: f32| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let mut v = View::new("Minecraft 26.4.1, version 0.1.0-alpha.2".into());
    v.address = "Join at localhost, or at home 203.0.113.25".into();
    let names = ["Admin", "Bob", "Michael_the_Builder", "Anna", "Zed", "Kiki"];
    let players = names.iter().enumerate().map(|(i, n)| Guest { name: (*n).into(), place: ["Overworld", "Nether", "End"][i % 3].into(), ping: 12 + 31 * i as i32, operator: i < 2 }).collect();
    for i in 0..120 {
        let t = i as f32;
        v.glance(Glance { tick: 6.0 + (t / 9.0).sin() * 2.0 + (t * 7.7).sin().abs() * 1.5 + if i == 80 { 14.0 } else { 0.0 }, worst: 14.2, per_second: 20.0, wanted: 20.0, players: Vec::new(), places: 100, entities: 1843, chunks: 12_441, spawn: [12, 70, -40] });
    }
    v.glance.players = players;
    let real = Meter::default().read();
    v.load = Load { threads: (0..24).map(|i| ((i * 37 % 100) as f32 / 100.0).powi(2)).collect(), own: 0.14, memory: 431 << 20, ..real };
    for i in 0..40 {
        v.say(Kind::Said, &format!("[12:{:02}:07] Anna moved into the region {i} and found a very long line that has to be broken because it does not fit into the console", i % 60));
    }
    v.say(Kind::Warning, "[12:41:10] WARNING: the world was 2.4 s behind and skips that time");
    v.say(Kind::Typed, "> list");
    v.say(Kind::Said, "[12:41:15] 6 players online: Admin, Bob, Michael_the_Builder, Anna, Zed, Kiki");
    v.typed.insert("say Welcome");
    let person = |n: &str, operator, waits| Person { name: n.into(), operator, waits };
    let mut known: Vec<_> = names.iter().enumerate().map(|(i, n)| person(n, i < 2, false)).collect();
    known.extend([person("Newcomer", false, true), person("Second", true, true), person("Third", false, false), person("Fourth", false, false)]);
    v.hear_people(People { open: false, address: Some("play.example.com".into()), known, knocks: if a.get(7).is_some_and(|w| w.contains("knock")) { vec!["Dave".into(), "FliP0x".into()] } else { Vec::new() }, banned: vec![("Griefer".into(), "blew up the town hall twice".into()), ("Spammer99".into(), String::new())] });
    let text = std::fs::read_to_string("crates/vs-world/src/settings.rs").unwrap_or_default();
    let (mut page, mut help) = (String::new(), false);
    for l in text.lines().skip_while(|l| !l.starts_with("settings! {")) {
        let q: Vec<&str> = l.trim().split('"').collect();
        if l.ends_with("\" {") && q.len() == 3 {
            page = q[1].into();
        } else if q.len() == 5 && l.ends_with(',') {
            let n: Vec<i32> = q[2].split(['(', ')', ',']).filter_map(|n| n.trim().parse().ok()).collect();
            let value = if n.len() == 3 { Value::Number(n[0], n[1], n[2]) } else { Value::Switch(q[2].contains("true")) };
            v.rows.push(Row { page: page.clone(), key: q[1].into(), label: q[3].into(), help: String::new(), value });
            help = true;
        } else if std::mem::take(&mut help) {
            v.rows.last_mut().unwrap().help = l.trim().trim_matches([';', '"']).replace("\\\"", "\"");
        }
    }
    // What is to be seen: a page and, separated by commas, what is open.
    for what in a.get(7).map_or("", |w| w.as_str()).split(',') {
        match what {
            "whitelist" => _ = v.act(Deed::Page(Page::Whitelist)),
            "settings" => _ = v.act(Deed::Page(Page::Settings)),
            "answer" => v.answer = Some(Answer { text: "Newcomer may join now, at play.example.com. With Voxspire Suite, this line under \"Use an invite\" adds the server for them:".into(), refused: false, copy: Some("voxspire:x".into()) }),
            "menu" => {
                v.mouse = (850.0, 330.0);
                v.act(Deed::Menu("Bob".into()));
                v.mouse = (870.0, 400.0);
            }
            "teleport" => _ = v.act(Deed::Ask(Ask::Teleport, "Bob".into())),
            "ban" => _ = v.act(Deed::Ask(Ask::Ban, "Bob".into())),
            "new" => {
                let mut n = View::new(v.version.clone());
                (n.address, n.rows, n.load) = (v.address.clone(), v.rows.clone(), Load { threads: v.load.threads.clone(), ..real });
                n.glance(Glance { per_second: 20.0, wanted: 20.0, ..Glance::default() });
                n.hear_people(People::default());
                v = n;
            }
            "stop" => _ = v.act(Deed::Ask(Ask::Stop, String::new())),
            "hints" => {
                v.typed = Field::new("give Bob dia");
                v.hear_hints("give Bob dia", ["diamond", "diamond_axe", "diamond_block", "diamond_boots", "diamond_chestplate", "diamond_helmet", "diamond_hoe", "diamond_ore", "diamond_pickaxe", "diamond_shovel"].map(str::to_owned).to_vec());
                v.tab(false);
            }
            w => _ = w.parse().map(|n| v.act(Deed::Section(n))),
        }
    }
    if a.len() > 6 && n(5, -1.0) >= 0.0 {
        v.mouse = (n(5, -1.0), n(6, -1.0));
    }
    let (w, h) = (n(2, 1000.0) as usize, n(3, 660.0) as usize);
    let mut f = vs_window::paint::Fonts::find().expect("fonts");
    let start = std::time::Instant::now();
    let dots = picture(&mut v, &mut f, w, h, n(4, 1.0));
    let first = start.elapsed();
    picture(&mut v, &mut f, w, h, n(4, 1.0));
    println!("first {first:?}, again {:?}", start.elapsed() - first);
    std::fs::write(&a[1], dots.iter().flat_map(|d| [(d >> 16) as u8, (d >> 8) as u8, *d as u8]).collect::<Vec<_>>()).unwrap();
}
