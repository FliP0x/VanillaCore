//! Places that everybody can travel to.

use voxspire_plugin::*;

struct Warps;
plugin!(Warps);

fn list() -> String {
    let all = server().names("warp/");
    if all.is_empty() {
        return "There are no warps yet. Operators make one with /setwarp <name>".into();
    }
    format!("Warps: {}", all.iter().map(|n| &n["warp/".len()..]).collect::<Vec<_>>().join(", "))
}

impl Plugin for Warps {
    fn about() -> About {
        About {
            name: "warps".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            text: "Places that everybody can travel to".into(),
            on: vec![],
            commands: vec![command("warp* name:word", "Takes you to a warp, or lists them"), operators("setwarp name:word", "Makes a warp where you stand"), operators("delwarp name:word", "Removes a warp")],
        }
    }

    fn command(c: &Command) -> Result<String, String> {
        let name = c.rest.trim().to_lowercase();
        let key = format!("warp/{name}");
        let missing = || format!("There is no warp called {name}. {}", list());
        match c.name.as_str() {
            "warp" if name.is_empty() => Ok(list()),
            "warp" => {
                let me = c.by.as_ref().ok_or("Only players can travel")?;
                me.send(&server().get(&key).ok_or_else(missing)?, &name);
                Ok(String::new())
            }
            "setwarp" => {
                let me = c.by.as_ref().ok_or("Only players can make warps")?;
                if name.is_empty() || name.len() > 24 || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    return Err("A warp is named with letters and digits, 24 at most".into());
                }
                server().set(&key, &me.spot());
                Ok(format!("Everybody can come here now with /warp {name}"))
            }
            _ => {
                server().get::<Spot>(&key).ok_or_else(missing)?;
                server().forget(&key);
                Ok(format!("The warp {name} is gone"))
            }
        }
    }
}
