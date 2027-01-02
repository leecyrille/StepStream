use super::*;
use serde_json::json;

struct Pc {
    _dir: tempfile::TempDir,
    store: ConfigStore,
    online: Online,
    now: f64,
}

impl Pc {
    fn new(online: impl FnOnce(&Path) -> Online) -> Pc {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path()).unwrap();
        let mut online = online(dir.path());
        online.dir = dir.path().join("online");
        std::fs::create_dir_all(online.dir.join(worker::QUEUE)).unwrap();
        Pc {
            _dir: dir,
            store,
            online,
            now: 0.0,
        }
    }

    fn connect(&mut self, profile: &str, id: u64, token: &str) {
        let me = json!({ "id": id, "name": "Lee", "ranked": true });
        self.online
            .accounts
            .connect(profile, token, &me, now_unix());
        self.online.tell_tokens();
        self.online.watch.entry(profile.into()).or_default();
    }

    fn speed(&mut self, speed: &str) {
        let mut patch = serde_json::Map::new();
        patch.insert("speed_mod".into(), json!(speed));
        self.store.launcher_update("1X", &patch).unwrap();
    }

    fn preset(&self) -> &stepcraft_config::Launcher {
        self.store.launchers().get("1X").unwrap()
    }

    /// The server's answer to "any settings?".
    fn settings(&mut self, version: u64, at: u64, data: Value) {
        let v = json!({ "version": version, "at": at, "label": "Den", "data": data,
            "versions": [{ "version": version, "at": at, "label": "Den" }] });
        self.online.take_settings(&mut self.store, "1X", &v);
    }
}

#[test]
fn settings_are_asked_about_once_then_the_newest_count() {
    let mut a = Pc::new(|_| Online::disabled());
    let mut b = Pc::new(|_| Online::disabled());
    a.speed("C450");
    a.store
        .set("settings.gameplay.timing", json!("ddr"))
        .unwrap();
    a.store.favorite_add("Pack/Song").unwrap();
    // Through text, as it goes to the server and back.
    let send = |pc: &Pc| -> Value {
        let v = local(&pc.store, "1X", true, &Value::Null).unwrap();
        serde_json::from_str(&v.to_string().replace(".0,", ",")).unwrap()
    };
    b.connect("1X", 7, "t");
    b.settings(3, 100, send(&a));
    assert_eq!(b.online.question("1X").unwrap().label, "Den");
    assert_eq!(b.preset().speed_mod.to_string(), "1X", "not without asking");
    b.online.answer(&mut b.store, "1X", true);
    assert_eq!(b.preset().speed_mod.to_string(), "C450");
    assert_eq!(b.store.settings().gameplay.timing.key(), "ddr");
    assert!(b.store.profile().favorites.contains("Pack/Song"));
    assert!(b.online.question("1X").is_none());
    // Nothing here counts as a change now.
    b.online.follow_settings(&b.store, 10.0);
    b.online.follow_settings(&b.store, 20.0);
    assert!(!b.online.watch["1X"].busy);

    // Newer ones from the other PC come in by themselves.
    a.speed("C500");
    b.settings(4, 200, send(&a));
    assert_eq!(b.preset().speed_mod.to_string(), "C500");
    // Changed here after that: the older ones from there don't.
    b.speed("C600");
    b.online.follow_settings(&b.store, 30.0);
    a.speed("C400");
    b.settings(5, 300, send(&a));
    assert_eq!(b.preset().speed_mod.to_string(), "C600");
    b.online.follow_settings(&b.store, 40.0);
    assert!(b.online.watch["1X"].busy, "on its way to the server");
}

#[test]
fn what_belongs_to_the_pc_stays() {
    let a = Pc::new(|_| Online::disabled());
    let v = a.store.followed("1X").unwrap().to_string();
    for word in [
        "resolution",
        "offset",
        "device",
        "debounce",
        "song_roots",
        "vsync",
        "\"name\"",
    ] {
        assert!(!v.contains(word), "{word} in {v}");
    }
    for word in ["speed_mod", "noteskin", "timing", "accuracy", "colors"] {
        assert!(v.contains(word), "{word}");
    }
}

/// Lee, Jan 2, 2027: "Make sure we are not synching settings which would not
/// work between different computers like performance options". A new setting
/// follows the player only once it is on this list.
#[test]
fn only_these_settings_follow() {
    use stepcraft_config::ConfigFile::{self, Launchers, Settings};
    let has = |file: ConfigFile, part: &str| -> Vec<String> {
        let schema = ConfigStore::json_schema(file);
        let defs = schema["definitions"].as_object().unwrap();
        let of = defs
            .get(part)
            .unwrap_or_else(|| panic!("{part} of {:?}", defs.keys()));
        let of = of["properties"].as_object().unwrap();
        of.keys().cloned().collect()
    };
    let check = |file, part: &str, follow: &str, stay: &str| {
        let mut want: Vec<&str> = follow.split_whitespace().collect();
        want.extend(stay.split_whitespace());
        want.sort_unstable();
        let mut has = has(file, part);
        has.sort_unstable();
        assert_eq!(
            has, want,
            "{part}: does a new setting work the same on every PC? If not, it belongs in \
             PRESET_STAYS or GAMEPLAY_STAYS (stepcraft-config/src/store.rs). Then put it here \
             and in docs/ONLINE.md"
        );
        let pc = Pc::new(|_| Online::disabled());
        let sent = pc.store.followed("1X").unwrap().to_string();
        for s in stay.split_whitespace() {
            assert!(!sent.contains(&format!("\"{s}\":")), "{s} is sent");
        }
    };
    let side = "speed_mod min nominal max difficulty noteskin fast_slow mods";
    check(Launchers, "SideSettings", side, "");
    check(
        Launchers,
        "Launcher",
        &format!("{side} fail background_brightness"),
        "name session_only joined play_style other_side",
    );
    check(
        Settings,
        "GameplaySettings",
        "timing scoring level_scale judge_windows most_played_n recent_n double_tap_ms \
         hold_start_exit_ms hold_back_exit_ms noteskin noteskin_p2 noteskin_p3 noteskin_p4",
        "debounce_release_ms",
    );
    check(
        Settings,
        "ThemeSettings",
        "colors players judgment fonts",
        "",
    );
    // Nothing else of the settings, and of the display's only where the pace
    // is shown.
    let pc = Pc::new(|_| Online::disabled());
    let sent = pc.store.followed("1X").unwrap();
    let mut parts: Vec<&String> = sent.as_object().unwrap().keys().collect();
    parts.sort_unstable();
    let mut want = vec!["preset"];
    want.extend(SHARED);
    want.sort_unstable();
    assert_eq!(parts, want);
}

/// What PC `a` has on the server, as the answer to "any settings?".
fn answer(a: &Pc, profile: &str) -> Value {
    json!({ "version": 3, "at": 100, "label": "Den",
        "data": local(&a.store, profile, true, &Value::Null).unwrap(),
        "versions": [{ "version": 3, "at": 100, "label": "Den" }] })
}

fn sign_in_first(pc: &mut Pc, me: &Value) -> String {
    let side = stepcraft_config::PlayStyle::Keyboard;
    let name = pc.online.connect_any(&mut pc.store, side, "t", me).unwrap();
    pc.online.watch.entry(name.clone()).or_default();
    name
}

/// Lee, Jan 2, 2027: no settings to fill in before signing in.
#[test]
fn signing_in_first_brings_the_profile() {
    let mut a = Pc::new(|_| Online::disabled());
    a.speed("C550");
    a.store
        .set("settings.gameplay.timing", json!("ddr"))
        .unwrap();
    let me = json!({ "id": 7, "name": "Le.e", "ranked": true });
    let mut b = Pc::new(|_| Online::disabled());
    let name = sign_in_first(&mut b, &me);
    assert_eq!(name, "Lee", "without what a profile's name can't have");
    assert!(b.online.arriving("Lee"));
    b.online
        .take_settings(&mut b.store, "Lee", &answer(&a, "1X"));
    let speed = |pc: &Pc, name: &str| pc.store.launchers().get(name).unwrap().speed_mod;
    assert_eq!(speed(&b, "Lee").to_string(), "C550");
    assert_eq!(b.store.settings().gameplay.timing.key(), "ddr");
    assert!(b.online.question("Lee").is_none(), "nothing to lose here");
    assert!(!b.online.arriving("Lee") && b.online.has_settings("Lee"));
    b.online.follow_settings(&b.store, 10.0);
    b.online.follow_settings(&b.store, 20.0);
    assert!(!b.online.watch["Lee"].busy, "nothing to send back");

    // Again: the same profile, not a second one.
    assert_eq!(sign_in_first(&mut b, &me), "Lee");
    b.online.sign_out("Lee");
    assert_eq!(sign_in_first(&mut b, &me), "Lee");
    assert!(b.online.has_settings("Lee") && !b.online.arriving("Lee"));
    // Deleted here, and back: everything comes in again.
    b.store.launcher_delete("Lee").unwrap();
    b.online.follow_presets(&b.store);
    b.online.accounts.before[0].read_to = 40;
    let name = sign_in_first(&mut b, &me);
    assert!(b.online.arriving(&name));
    assert_eq!(b.online.account(&name).unwrap().read_to, 0);
}

#[test]
fn signing_in_first_asks_before_it_changes_what_others_use() {
    let a = Pc::new(|_| Online::disabled());
    let mut b = Pc::new(|_| Online::disabled());
    b.store.favorite_add("Pack/Song").unwrap();
    b.store.launcher_duplicate("1X", "Lee").unwrap();
    b.store
        .record_player_play("Lee 2", "2026-12-26", 9)
        .unwrap();
    let me = json!({ "id": 7, "name": "Lee", "ranked": true });
    let name = sign_in_first(&mut b, &me);
    assert_eq!(name, "Lee 3", "not among somebody else's results");
    b.online
        .take_settings(&mut b.store, &name, &answer(&a, "1X"));
    assert_eq!(
        b.store.launchers().get(&name).unwrap().speed_mod,
        b.preset().speed_mod,
        "the profile's own are there"
    );
    assert!(b.online.question(&name).unwrap().shared_only);
    assert!(b.store.profile().favorites.contains("Pack/Song"));
    b.online.answer(&mut b.store, &name, false);
    assert!(b.store.profile().favorites.contains("Pack/Song"));

    // Somebody new has nothing saved: the profile's settings come next.
    let mut c = Pc::new(|_| Online::disabled());
    let name = sign_in_first(&mut c, &json!({ "id": 9, "name": "Zoe", "ranked": false }));
    let none = json!({ "version": 0, "versions": [] });
    c.online.take_settings(&mut c.store, &name, &none);
    assert!(!c.online.arriving(&name) && !c.online.has_settings(&name));
}

#[test]
fn a_second_player_doesnt_change_the_pcs_theme() {
    let mut a = Pc::new(|_| Online::disabled());
    a.store.launcher_duplicate("1X", "Kid").unwrap();
    a.connect("1X", 7, "t");
    a.connect("Kid", 8, "u");
    a.online.accounts.profiles.get_mut("1X").unwrap().since = 5;
    let base = json!({ "gameplay": { "timing": "ddr" }, "preset": {} });
    let l = local(&a.store, "Kid", false, &base).unwrap();
    assert_eq!(l["gameplay"], base["gameplay"], "kept as the server has it");
    let mut l = l;
    let side = &mut l["preset"]["sides"]["pad"];
    assert!(side["speed_mod"].is_string());
    side["speed_mod"] = "C300".into();
    let v = json!({ "version": 2, "at": 9, "data": { "gameplay": { "timing": "ddr" },
        "preset": l["preset"] } });
    a.online.take_settings(&mut a.store, "Kid", &v);
    a.online.answer(&mut a.store, "Kid", true);
    assert_eq!(
        a.store
            .launchers()
            .get("Kid")
            .unwrap()
            .speed_mod
            .to_string(),
        "C300"
    );
    assert_eq!(a.store.settings().gameplay.timing.key(), "itg");
}

/// One PC has the dance pad, the other only a keyboard.
#[test]
fn both_sides_follow_and_the_one_in_use_stays() {
    use stepcraft_config::PlayStyle::{Keyboard, Pad};
    let mut a = Pc::new(|_| Online::disabled());
    let mut b = Pc::new(|_| Online::disabled());
    for (side, speed) in [(Pad, "C450"), (Keyboard, "C700")] {
        a.store.use_side("1X", side).unwrap();
        a.speed(speed);
    }
    let mods = json!({ "mods": ["Mirror"] });
    a.store
        .launcher_update("1X", mods.as_object().unwrap())
        .unwrap();
    let v = local(&a.store, "1X", true, &Value::Null).unwrap();
    assert!(v["preset"]["speed_mod"].is_null(), "only under its side");
    b.store.apply_followed("1X", &v).unwrap();
    let l = b.preset().clone();
    assert_eq!(
        (l.play_style, l.speed_mod.to_string()),
        (Pad, "C450".into())
    );
    let keys = l.on(Keyboard);
    assert_eq!(keys.speed_mod.to_string(), "C700");
    assert!(l.mods.is_default() && !keys.mods.is_default());
    // Which side is in use is no difference.
    assert_eq!(local(&b.store, "1X", true, &Value::Null).unwrap(), v);

    // A new PC, and a player who only has a keyboard side.
    let mut c = Pc::new(|_| Online::disabled());
    let mut only = v.clone();
    only["preset"]["sides"]
        .as_object_mut()
        .unwrap()
        .remove("pad");
    c.store.apply_followed("1X", &only).unwrap();
    let l = c.preset().clone();
    assert_eq!(l.speed_mod.to_string(), "C700");
    assert!(l.play_style == Keyboard && l.other_side.is_none());
}

/// Two profiles of one person become one (also from MCP, while the game runs).
#[test]
fn joined_profiles_stay_connected_and_send_the_rest() {
    let mut a = Pc::new(|_| Online::disabled());
    a.store.launcher_duplicate("1X", "Keys").unwrap();
    let keyboard = stepcraft_config::PlayStyle::Keyboard;
    a.store.use_side("Keys", keyboard).unwrap();
    for (name, plays) in [("1X", 2), ("Keys", 3)] {
        for _ in 0..plays {
            a.store.record_player_play(name, "2026-12-26", 100).unwrap();
        }
    }
    a.connect("Keys", 8, "u");
    a.connect("1X", 7, "t");
    a.online.accounts.profiles.get_mut("Keys").unwrap().since = 9;
    a.online.accounts.profiles.get_mut("1X").unwrap().since = 5;
    a.online.send_results(&a.store);
    let sent = &mut a.online.accounts.profiles.get_mut("1X").unwrap().sent;
    assert_eq!(sent.plays, 2);
    (sent.skill_to, sent.scores_to) = (1000, 1000);

    a.store.join_profiles("1X", "Keys", "Lee").unwrap();
    a.online.follow_presets(&a.store);
    a.online.follow_presets(&a.store);
    let names: Vec<_> = a.online.accounts.profiles.keys().cloned().collect();
    assert_eq!(names, ["Lee"]);
    assert_eq!(a.online.account("Lee").unwrap().user, 7, "the first one");
    a.online.send_results(&a.store);
    let sent = &a.online.account("Lee").unwrap().sent;
    assert_eq!((sent.plays, sent.skill_to, sent.scores_to), (5, 0, 0));
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let to = to.join(e.file_name());
        if e.path().is_dir() {
            copy_folder(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

fn a_play() -> Play {
    let (body, chart) = (json!({ "input": "pad" }), json!({}));
    Play { body, chart }
}

#[test]
fn only_what_was_chosen_goes_online() {
    let mut a = Pc::new(|_| Online::disabled());
    a.store.launcher_duplicate("1X", "Kid").unwrap();
    for name in ["1X", "Kid"] {
        a.store.record_player_play(name, "2026-12-26", 100).unwrap();
    }
    let waiting = |a: &Pc| {
        std::fs::read_dir(a.online.dir.join(worker::QUEUE))
            .unwrap()
            .count()
    };
    // Connected, but the question what goes online is open.
    let me = json!({ "id": 8, "name": "Kid", "ranked": null });
    a.online.accounts.connect("Kid", "u", &me, 5);
    a.online.send_results(&a.store);
    assert!(a.online.send_play("Kid", a_play()).is_none());
    assert_eq!(waiting(&a), 0);
    // Only the PCs: results, but no plays.
    a.online.set_ranked(&a.store, "Kid", false);
    a.online.send_results(&a.store);
    assert!(a.online.send_play("Kid", a_play()).is_none());
    assert_eq!(waiting(&a), 1);
    // The server's old answer doesn't undo a choice it hasn't heard of.
    a.online.take_me("Kid", &json!({ "id": 8, "ranked": true }));
    assert!(!a.online.account("Kid").unwrap().ranks());
    // Off: nothing at all, while the other profile goes on.
    a.connect("1X", 7, "t");
    a.online.set_on("Kid", false);
    a.store.record_player_play("Kid", "2026-12-26", 9).unwrap();
    a.online.send_results(&a.store);
    assert_eq!(waiting(&a), 2, "only 1X's");
    assert!(a.online.send_play("1X", a_play()).is_some());
    // Removing asks for all of it, also after a smaller wish.
    a.online.remove("Kid", true);
    a.online.remove("Kid", false);
    let asked = &a.online.account("Kid").unwrap().asked;
    assert_eq!(*asked, json!({ "ranked": false, "remove": "all" }));
}

/// Two PCs and the real server on this PC (docs/ONLINE.md), over the network:
/// `STEPCRAFT_ONLINE_SERVER=http://127.0.0.1:8787 cargo test -p stepcraft
/// two_pcs_and_a_server -- --ignored`
#[test]
#[ignore = "needs the test server"]
fn two_pcs_and_a_server() {
    let get = |path: &str| -> Value {
        let url = format!("{}{path}", std::env::var(SERVER_ENV).unwrap());
        let out = std::process::Command::new("curl")
            .args(["-s", &url])
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let until = |pcs: &mut [&mut Pc], what: &str, done: &dyn Fn(&[&mut Pc]) -> bool| {
        for _ in 0..200 {
            for p in pcs.iter_mut() {
                p.now += 1.0;
                p.online.update(&mut p.store, p.now, false);
            }
            if done(pcs) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("never: {what}");
    };
    let waiting = |p: &Pc| {
        let files = std::fs::read_dir(p.online.dir.join(worker::QUEUE)).unwrap();
        files.count()
    };
    // Somebody new each time: the server may still run from the last.
    let who = format!("Pcs{}", std::process::id());
    let mut a = Pc::new(Online::start);
    let mut b = Pc::new(Online::start);
    a.speed("C450");
    a.store.record_player_play("1X", "2026-12-26", 100).unwrap();
    // By code, as a player does.
    for pc in [&mut a, &mut b] {
        pc.online.connect("1X");
        until(&mut [pc], "a code", &|p| {
            p[0].online
                .link
                .as_ref()
                .is_some_and(|l| !l.code.is_empty())
        });
        let code = pc.online.link.as_ref().unwrap().code.clone();
        get(&format!("/test/sign-in?name={who}&code={code}"));
        until(&mut [pc], "connected", &|p| {
            p[0].online.account("1X").is_some()
        });
        assert_eq!(pc.online.account("1X").unwrap().name, who);
        // Asked once: the second PC knows the answer from the server.
        if pc.online.account("1X").unwrap().ranked.is_none() {
            pc.online.set_ranked(&pc.store, "1X", true);
        }
        until(&mut [pc], "settings known", &|p| {
            p[0].online
                .watch
                .get("1X")
                .is_some_and(|w| w.known && !w.busy)
                && (p[0].online.question("1X").is_some()
                    || p[0].online.account("1X").unwrap().settings.version > 0)
        });
    }
    b.online.answer(&mut b.store, "1X", true);
    assert_eq!(b.preset().speed_mod.to_string(), "C450");
    let plays = |p: &Pc| {
        p.store
            .profile()
            .players
            .get("1X")
            .map_or(0, |d| d.plays_total)
    };
    until(&mut [&mut a, &mut b], "the first play on both", &|p| {
        plays(p[1]) == 1
    });
    // A play on B while A is off, and B closes.
    b.store.record_player_play("1X", "2026-12-26", 50).unwrap();
    b.speed("C500");
    b.online.finish(&b.store);
    a.now += ASK_EVERY;
    until(&mut [&mut a], "the second play and the speed", &|p| {
        plays(p[0]) == 2 && p[0].preset().speed_mod.to_string() == "C500"
    });
    assert_eq!(a.store.profile().players["1X"].steps_total, 150);
    // A PC set up from a copy of A's folder. Both go on playing, and each
    // gets what the other did, though the copy knew nothing of either.
    a.online.save();
    let copy = tempfile::tempdir().unwrap();
    copy_folder(a._dir.path(), copy.path());
    let mut c = Pc {
        store: ConfigStore::open(copy.path()).unwrap(),
        online: Online::start(copy.path()),
        _dir: copy,
        now: 0.0,
    };
    for (pc, steps) in [(&mut a, 7), (&mut c, 8)] {
        pc.store
            .record_player_play("1X", "2026-12-26", steps)
            .unwrap();
        until(&mut [pc], "sent", &|p| waiting(p[0]) == 0);
    }
    a.now += ASK_EVERY;
    c.now += ASK_EVERY;
    until(&mut [&mut a, &mut c], "both plays on both", &|p| {
        p.iter().all(|p| plays(p) >= 4)
    });
    // One more look: nothing is counted twice.
    a.now += ASK_EVERY;
    let old = a.now;
    until(&mut [&mut a], "a while", &|p| p[0].now > old + 40.0);
    assert_eq!((plays(&a), plays(&c)), (4, 4));
    // A ranked play of a chart nobody has sent.
    let text = "dance-single\nB 0 120000\n1 0 0\n1 960 1\n";
    let steps = stepcraft_chart::HashedChart::parse(text).unwrap().steps;
    let chart = json!({ "steps": steps, "text": text, "title": "T", "artist": "A",
        "difficulty": "Easy", "meter": 1 });
    let body = json!({ "v": 1, "chart": { "steps": steps }, "at": now_unix(), "input": "pad",
        "speed": "C450", "mods": "", "rate": 1.0, "timing": "itg", "game": "x",
        "presses": [[i64::from(std::process::id() % 1_000), 0, 1], [9_000, 0, 0], [1_000_100, 1, 1], [1_010_000, 1, 0]] });
    let id = a.online.send_play("1X", Play { body, chart }).unwrap();
    until(&mut [&mut a], "ranked", &|p| {
        matches!(p[0].online.play_state(&id), Some(PlayState::Ranked(_)))
    });
    let q = Query {
        steps,
        keyboard: false,
        speed: "any",
        slow: false,
        friends: false,
        scoring: Scoring::Itg,
        profile: "1X".into(),
        title: String::new(),
    };
    a.online.board(&q, a.now);
    until(&mut [&mut a], "the ranking", &|p| {
        p[0].online.shown_board(&q).is_some()
    });
    let board = a.online.shown_board(&q).unwrap().clone().unwrap();
    assert!(board.top.iter().any(|e| e.me && e.score == 1_000_000));
    // It was on a keyboard after all: the other ranking has it now.
    a.online.played_on_keyboard(&id);
    let q = Query {
        keyboard: true,
        ..q
    };
    until(&mut [&mut a], "moved to the keyboards", &|p| {
        waiting(p[0]) == 0
    });
    // Its answer makes the rankings be asked for again (a screen does).
    let old = a.now;
    until(&mut [&mut a], "the answer", &|p| p[0].now > old + 5.0);
    a.now += BOARD_KEEPS;
    a.online.board(&q, a.now);
    until(&mut [&mut a], "the keyboard ranking", &|p| {
        p[0].online.shown_board(&q).is_some()
    });
    let mine = |p: &Pc| {
        let board = p.online.shown_board(&q).unwrap().clone().unwrap();
        board.top.iter().any(|e| e.me)
    };
    assert!(mine(&a));
    // Off, and what is there goes. The other PC hears of the rankings.
    a.online.set_ranked(&a.store, "1X", false);
    a.online.remove("1X", false);
    until(&mut [&mut a], "removed", &|p| {
        p[0].online.account("1X").unwrap().asked.is_null()
    });
    a.now += BOARD_KEEPS;
    a.online.board(&q, a.now);
    until(&mut [&mut a], "the ranking without the play", &|p| {
        p[0].online.shown_board(&q).is_some_and(|_| !mine(p[0]))
    });
    let mut b = Pc {
        online: Online::start(b._dir.path()),
        ..b
    };
    until(&mut [&mut b], "not ranked on the other PC", &|p| {
        p[0].online.account("1X").unwrap().ranked == Some(false)
    });
    a.online.sign_out("1X");
    assert!(a.online.account("1X").is_none());
    a.online.finish(&a.store);
}

#[test]
fn the_song_list_is_sent_only_when_asked_for() {
    let mut a = Pc::new(|_| Online::disabled());
    let (jobs, take) = std::sync::mpsc::channel();
    a.online.jobs = Some(jobs);
    a.online.server = Some("http://127.0.0.1:1".into());
    a.connect("1X", 7, "t");
    let one = format!("s1:{}", "ab".repeat(32));
    let two = format!("s1:{}", "cd".repeat(32));
    let have = [one.as_str(), &two, &one, ""];
    let sent = || -> Vec<(Key, Value)> {
        let calls = take.try_iter().filter_map(|j| match j {
            Job::Call {
                key: key @ Key::Songs(..),
                body,
                ..
            } => Some((key, body)),
            _ => None,
        });
        calls.collect()
    };
    a.online.accounts.profiles.get_mut("1X").unwrap().ranked = Some(false);
    a.online.follow_songs(1, have.into_iter(), 0.0);
    assert!(sent().is_empty(), "not with \"Sync only\"");
    let me = |ranked: bool, has: bool| json!({ "id": 7, "name": "1X", "ranked": ranked, "collection": has });
    a.online.take_me("1X", &me(true, false));
    a.online.follow_songs(1, [].into_iter(), 1.0);
    assert!(sent().is_empty(), "no songs is a drive that is off");
    a.online.follow_songs(2, have.into_iter(), 2.0);
    let (key, body) = sent().remove(0);
    assert_eq!(
        body,
        json!({ "charts": ["abababababababab", "cdcdcdcdcdcdcdcd"] })
    );
    let ok = Ok(json!({ "ok": true }));
    let failed = Err(Failure::offline("No connection"));
    a.online.answered(&mut a.store, key.clone(), failed, 3.0);
    a.online.follow_songs(2, have.into_iter(), 4.0);
    assert!(sent().is_empty(), "not again at once");
    a.online.follow_songs(2, have.into_iter(), 1000.0);
    assert_eq!(sent().len(), 1);
    a.online.answered(&mut a.store, key, ok.clone(), 1001.0);
    a.online.follow_songs(3, have.into_iter(), 1002.0);
    assert!(sent().is_empty(), "the same songs");
    a.online.take_me("1X", &me(true, true));
    a.online.follow_songs(3, have.into_iter(), 1002.0);
    assert!(sent().is_empty(), "the server still has them");
    a.online.take_me("1X", &me(true, false));
    a.online.follow_songs(3, have.into_iter(), 1002.0);
    let (key, _) = sent().remove(0);
    a.online.answered(&mut a.store, key, ok.clone(), 1002.0);
    a.online.set_songs("1X", false);
    a.online.follow_songs(3, have.into_iter(), 1003.0);
    let (key, body) = sent().remove(0);
    assert_eq!(body, json!({ "charts": null }), "taken back");
    a.online.answered(&mut a.store, key, ok, 1004.0);
    a.online.follow_songs(4, have.into_iter(), 1005.0);
    assert!(sent().is_empty());
}

#[test]
fn songs_that_are_not_ranked_go_out_only_after_the_player_was_told() {
    let mut a = Pc::new(|_| Online::disabled());
    a.connect("1X", 7, "t");
    let waiting = |a: &Pc| {
        let q = std::fs::read_dir(a.online.dir.join(worker::QUEUE)).unwrap();
        q.count()
    };
    let play = || Play {
        body: json!({}),
        chart: json!({}),
    };
    // Joined before the game did this: the wheel says it first.
    a.online.send_try("1X", play());
    assert_eq!(waiting(&a), 0);
    a.online.show_tries(&["Kid"], 0.0);
    assert!(a.online.passed_card.is_none(), "not connected");
    a.online.show_tries(&["1X"], 0.0);
    assert!(a.online.passed_card.is_some());
    // Gone from the wheel before anybody could read it: said again.
    a.online.show_tries(&["1X"], 1.0);
    a.online.send_try("1X", play());
    assert_eq!(waiting(&a), 0);
    a.online.show_tries(&["1X"], 60.0);
    assert!(a.online.passed_card.as_ref().unwrap().until > 60.0);
    a.online.show_tries(&["1X"], 67.0);
    a.online.send_try("1X", play());
    assert_eq!(waiting(&a), 1);
    a.online.passed_card = None;
    a.online.show_tries(&["1X"], 100.0);
    assert!(a.online.passed_card.is_none(), "once");

    a.online.set_tries("1X", false);
    a.online.send_try("1X", play());
    assert_eq!(waiting(&a), 1, "nothing new; the worker drops the rest");
    a.online.set_tries("1X", true);
    // Off the leaderboards, nothing goes out.
    let me = json!({ "id": 7, "name": "Lee", "ranked": false });
    a.online.take_me("1X", &me);
    a.online.send_try("1X", play());
    assert_eq!(waiting(&a), 1);
}

#[test]
fn being_passed_is_said_once_and_leads_to_the_song() {
    let mut a = Pc::new(|_| Online::disabled());
    a.connect("1X", 7, "t");
    let one = |by: &str, title: &str, c: &str, at: u64| {
        json!({ "by": by, "place": 1, "at": at, "steps": format!("s1:{}", c.repeat(64)), "title": title,
            "difficulty": "Hard", "meter": 9, "mine": 900_000, "theirs": 912_300 })
    };
    let me = |passed: Value| json!({ "id": 7, "name": "Lee", "ranked": true, "notices": true, "passed": passed });
    a.online
        .take_me("1X", &me(json!([one("Zoe", "Song", "a", 5)])));
    a.online.show_passed(&["Kid"], 0.0);
    assert!(a.online.passed_card.is_none(), "not theirs");
    assert!(
        a.online.passed_song(&["1X"]).is_none(),
        "not before the card"
    );
    a.online.show_passed(&["1X"], 0.0);
    let card = a.online.passed_card.take().unwrap();
    assert_eq!(card.title, "Zoe passed you on Song");
    assert!(card
        .detail
        .starts_with("Hard 9. You were number 1, and Zoe is ahead by 1.23%."));
    // The server may say it again before it knows.
    a.online
        .take_me("1X", &me(json!([one("Zoe", "Song", "a", 5)])));
    a.online.show_passed(&["1X"], 1.0);
    assert!(a.online.passed_card.is_none());
    // Several are one card.
    a.online.take_me(
        "1X",
        &me(json!([
            one("Bo", "Two", "b", 6),
            one("Cy", "Three", "c", 7)
        ])),
    );
    a.online.show_passed(&["1X", "Kid"], 2.0);
    let card = a.online.passed_card.take().unwrap();
    assert_eq!(card.title, "1X was passed on 2 leaderboards");
    assert!(card.detail.starts_with("The newest: Cy on Three, Hard 9."));
    a.online.go_to_passed(&["1X"]);
    let link = a.online.go_to.take().unwrap();
    assert_eq!(link.title.as_deref(), Some("Three"));
    assert_eq!(link.player.as_deref(), Some("Lee"));
    let next = a.online.passed_song(&["1X"]).unwrap();
    assert_eq!(next.label(), "Go to Two, Hard 9");
    a.online.set_notices("1X", false);
    assert!(a.online.passed_song(&["1X"]).is_none());
    // Levels go by the names people see.
    let mut own = one("Zoe", "Ours", "d", 9);
    own["difficulty"] = "Edit".into();
    own["level_name"] = "Expert+".into();
    let mut fifth = one("Zoe", "Fifth", "e", 8);
    fifth["difficulty"] = "Challenge".into();
    a.online.take_me("1X", &me(json!([own, fifth])));
    let names: Vec<String> = a.online.passed.iter().map(|p| p.label()).collect();
    assert_eq!(names, ["Go to Ours, Expert+ 9", "Go to Fifth, Expert 9"]);
}

#[test]
fn places_are_asked_together_and_remembered() {
    use super::places::{ordinal, Place};
    let (jobs, take) = std::sync::mpsc::channel();
    let mut a = Pc::new(|_| Online::disabled());
    a.online.jobs = Some(jobs);
    a.online.server = Some("http://127.0.0.1:1".into());
    a.connect("1X", 7, "t");
    let asked = || -> Vec<Key> {
        let calls = take.try_iter().filter_map(|j| match j {
            Job::Call {
                key: key @ Key::Places(..),
                ..
            } => Some(key),
            _ => None,
        });
        calls.collect()
    };
    let all: Vec<String> = ["a", "b", "c"]
        .iter()
        .map(|c| format!("s1:{}", c.repeat(64)))
        .collect();
    let ask = |o: &mut Online, seen: usize, now: f64| {
        o.ask_places("1X", false, all.iter().map(String::as_str), seen, now);
        asked()
    };
    a.online.set_places("1X", false);
    assert!(ask(&mut a.online, 1, 0.0).is_empty(), "turned off");
    a.online.set_places("1X", true);
    let key = ask(&mut a.online, 1, 2.0).remove(0);
    let hex = |i: usize| all[i][3..19].to_string();
    assert_eq!(
        key,
        Key::Places("1X".into(), false, vec![hex(0), hex(1), hex(2)])
    );
    assert!(ask(&mut a.online, 3, 5.0).is_empty(), "on its way");
    let v = json!({ "places": { hex(0): [2, 41] } });
    a.online.answered(&mut a.store, key, Ok(v), 6.0);
    let second = Place { rank: 2, total: 41 };
    assert_eq!(a.online.place("1X", false, &all[0]), Some(second));
    assert_eq!(a.online.place("1X", true, &all[0]), None, "the other side");
    assert_eq!(a.online.place("1X", false, &all[1]), None, "no score there");
    // Old answers show until the new one is here, also when it never comes.
    let key = ask(&mut a.online, 3, 700.0).remove(0);
    assert_eq!(a.online.place("1X", false, &all[0]), Some(second));
    let failed = Err(Failure::offline("No connection"));
    a.online.answered(&mut a.store, key, failed, 701.0);
    assert_eq!(a.online.place("1X", false, &all[0]), Some(second));
    a.online.forget_places();
    assert_eq!(ask(&mut a.online, 3, 702.0).len(), 1, "after a play");
    let said: Vec<String> = [1, 2, 3, 4, 11, 12, 13, 21, 102, 113].map(ordinal).into();
    assert_eq!(
        said.join(" "),
        "1st 2nd 3rd 4th 11th 12th 13th 21st 102nd 113th"
    );
}
