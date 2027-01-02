//! A box for each player, in which items are safe. Items of one player can also be sent to another.

use voxspire_plugin::*;

struct Deposit;
plugin!(Deposit);

const MOST: usize = 27;

fn read(d: Data) -> Vec<Item> {
    d.get("box").unwrap_or_default()
}

fn text(all: &[Item]) -> String {
    let one = |(i, x): (usize, &Item)| format!("{}: {} {}", i + 1, x.count, x.name);
    if all.is_empty() { "Your box is empty. /deposit puts in what you hold".into() } else { all.iter().enumerate().map(one).collect::<Vec<_>>().join(", ") }
}

impl Plugin for Deposit {
    fn about() -> About {
        About {
            name: "deposit".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            text: "A safe box for items".into(),
            on: vec![],
            commands: vec![command("deposit", "Puts what you hold into your box"), command("withdraw number:int/1/27", "Takes something out of your box"), command("box", "Shows what is in your box")],
        }
    }

    fn command(c: &Command) -> Result<String, String> {
        let me = c.by.as_ref().ok_or("Only players have a box")?;
        let mut all = read(me.data());
        match c.name.as_str() {
            "deposit" => {
                if all.len() >= MOST {
                    return Err("Your box is full".into());
                }
                let count = me.held().ok_or("You hold nothing")?.count;
                let i = me.take_held(count).ok_or("You hold nothing")?;
                let said = format!("Put {} {} into your box", i.count, i.name);
                all.push(i);
                me.data().set("box", &all);
                Ok(said)
            }
            "withdraw" => {
                let n: usize = c.rest.trim().parse().map_err(|_| "Say which one: /withdraw <number>")?;
                if n == 0 || n > all.len() {
                    return Err(format!("There is no number {n}. {}", text(&all)));
                }
                let i = all.remove(n - 1);
                if !me.give(&i) {
                    return Err("You have no room for it".into());
                }
                me.data().set("box", &all);
                Ok(format!("Took {} {} out", i.count, i.name))
            }
            _ => Ok(text(&all)),
        }
    }
}
