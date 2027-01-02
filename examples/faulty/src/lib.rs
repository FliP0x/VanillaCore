//! Does everything wrong that a plugin can do wrong. For tests.

use voxspire_plugin::*;

struct Faulty;
plugin!(Faulty);

static mut KEPT: i32 = 0;

impl Plugin for Faulty {
    fn about() -> About {
        About {
            name: "faulty".into(),
            version: "1".into(),
            text: "For tests".into(),
            on: On::ALL.iter().map(|o| *o as u8).collect(),
            commands: vec![command("faulty what:word* event:word", "Breaks in many ways"), command("paint colour:choice", "Asks for a colour"), command("pool what:word", "One pot for everybody")],
        }
    }

    fn command(c: &Command) -> Result<String, String> {
        // SAFETY: there is one thread.
        let calls = unsafe {
            KEPT += 1;
            KEPT
        };
        let count = |n: &str| server().get::<i32>(n).unwrap_or(0);
        if c.name == "pool" {
            // Items of one player go into data of the server, from where another takes them.
            let me = c.by.as_ref().ok_or("Only players")?;
            let mut all: Vec<Item> = server().get("pool").unwrap_or_default();
            match c.rest.trim() {
                "in" => all.push(me.take_held(1).ok_or("You hold nothing")?),
                "out" => {
                    let i = all.pop().ok_or("The pool is empty")?;
                    if !me.give(&i) {
                        return Err("No room".into());
                    }
                }
                _ => {}
            }
            server().set("pool", &all);
            return Ok(format!("pool {}", all.len()));
        }
        match c.rest.trim() {
            w if w.starts_with("no ") => {
                // From now on this event is refused, or changed if the name ends with a plus.
                server().set("no", &w[3..].to_string());
                return Ok(format!("no {}", &w[3..]));
            }
            "all" => {
                let of = |d: Data| d.names("n/").iter().map(|n| format!("{}={}", &n[2..], d.get::<i32>(n).unwrap_or(0))).collect::<Vec<_>>().join(" ");
                return Ok(format!("server {}; mine {}", of(server()), c.by.as_ref().map(|p| of(p.data())).unwrap_or_default()));
            }
            "last" => return Ok(c.by.as_ref().and_then(|p| p.data().get::<String>("last")).unwrap_or_default()),
            "menu" => {
                let me = c.by.as_ref().unwrap();
                let n = me.data().get::<i32>("n/Click").unwrap_or(0) + 1;
                me.show(&Menu { name: "shop".into(), title: "A shop".into(), rows: 2, items: vec![Some(item("diamond[custom_name=\"Buy\"]", 1)), None, Some(item("stone", n.min(64)))] });
                return Ok("shown".into());
            }
            "packet" => {
                c.by.as_ref().unwrap().packet("test:hello", b"hi");
                return Ok("sent".into());
            }
            "timer" => {
                c.by.as_ref().unwrap().after(5, "soon");
                after(5, "everybody");
                run("say from the plugin");
                return Ok("set".into());
            }
            "carry" => {
                let me = c.by.as_ref().unwrap();
                let (n, too_many, some) = (me.count("diamond"), me.take("diamond", 1000), me.take("diamond", 3));
                return Ok(format!("carried {n} {too_many} {some} left {}", me.count("diamond")));
            }
            "calls" => return Ok(format!("calls {calls}")),
            "counts" => return Ok(format!("broke {} died {} joined {} left {} mine {}", count("broke"), count("died"), count("joined"), count("left"), c.by.as_ref().map_or(0, |p| p.data().get::<i32>("broke").unwrap_or(0)))),
            _ => {}
        }
        // Everything after this has to come to nothing.
        let me = c.by.as_ref().ok_or("Only players")?;
        me.take_held(1).ok_or("You hold nothing")?;
        me.data().set("broke", &-1000);
        server().set("broke", &-1000);
        announce("this must not be read");
        match c.rest.trim() {
            "error" => Err("an error".into()),
            "panic" => panic!("on purpose"),
            "endless" => loop {
                std::hint::black_box(0);
            },
            "asking" => loop {
                online();
            },
            "memory" => {
                let mut all = Vec::new();
                loop {
                    all.push(vec![1u8; 1 << 20]);
                }
            }
            "deep" => {
                #[inline(never)]
                fn deeper(n: u64) -> u64 {
                    let a = std::hint::black_box([n; 32]);
                    deeper(n + a[3]) + a[1]
                }
                Ok(deeper(1).to_string())
            }
            w => Err(format!("what is {w}?")),
        }
    }

    fn event(on: On, e: &mut Event) -> Result<(), String> {
        let name = format!("{on:?}");
        if on.asks() {
            let no = server().get::<String>("no").unwrap_or_default();
            if no == name && on != On::ServerCommand {
                return Err(format!("No {name}"));
            }
            if no == format!("{name}+") {
                e.number *= 2.0;
                e.text = e.text.replace("cat", "dog");
            }
            if on == On::Complete {
                e.list.extend(["red", "green", "blue"].map(String::from));
            }
            if no == "Teleport+"
                && let Some(to) = &mut e.to
            {
                to.x += 5.0;
            }
            if on == On::ServerCommand {
                // Everything a test types would count, and the refusals have to be typed as well.
                return if no == name && e.text.starts_with("say") { Err("No say".into()) } else { Ok(()) };
            }
            if on == On::Click && e.screen == "shop" && e.number == 0.0 {
                e.player.as_ref().unwrap().tell("bought");
                e.player.as_ref().unwrap().close();
            }
            if on == On::Break && e.block.as_ref().is_some_and(|b| b.name == "gold_block") {
                return Err("Gold stays here".into());
            }
            if on == On::Chat && e.text.contains("spam") {
                return Err("No spam".into());
            }
            // Questions may only keep something for whoever is there.
            if let Some(p) = e.player.as_ref().filter(|_| on != On::Enter) {
                count(p.data(), &name);
                p.data().set("last", &format!("{e:?}"));
            }
            return Ok(());
        }
        if let (Some(p), true) = (&e.player, !matches!(on, On::Left)) {
            count(p.data(), &name);
            p.data().set("last", &format!("{e:?}"));
        } else {
            count(server(), &name);
        }
        let old = match on {
            On::Broke => {
                count_as(e.player.as_ref().unwrap().data(), "broke");
                "broke"
            }
            On::Died => "died",
            On::Joined => "joined",
            On::Left => "left",
            _ => return Ok(()),
        };
        count_as(server(), old);
        Ok(())
    }
}

fn count(d: Data, name: &str) {
    count_as(d, &format!("n/{name}"));
}

fn count_as(d: Data, name: &str) {
    d.set(name, &(d.get::<i32>(name).unwrap_or(0) + 1));
}
