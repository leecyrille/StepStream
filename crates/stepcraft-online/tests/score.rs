//! A play judged in the game and the same one on the server.

use stepcraft_chart::{parse_ssc, steps_text, HashedChart, NoteKind};
use stepcraft_config::scorings::itg_grade;
use stepcraft_config::Scoring;
use stepcraft_gameplay::PlayerSession;
use stepcraft_online::{presses, rules, score, Judged};

/// BPM changes, a stop, a delay, a warp, holds, a roll and mines, with more
/// decimals than the steps hash keeps, and an offset.
fn song() -> String {
    let measure =
        "1000\n0100\n0010\n0001\n,\n2001\n0M00\n3000\n0010\n,\n0400\n0000\n0300\n1001\n,\n";
    format!(
        "#VERSION:0.83;\n#OFFSET:-0.737;\n#BPMS:0=150.000427,16=174.998993,40=90.123456;\n\
         #STOPS:8=0.500317,24=0.123456;\n#DELAYS:30=0.250123;\n#WARPS:50=2.000;\n\
         #NOTEDATA:;\n#STEPSTYPE:dance-single;\n#DIFFICULTY:Hard;\n#METER:9;\n#NOTES:\n{}0000\n;\n",
        measure.repeat(8)
    )
}

/// A repeatable, sloppy player.
fn feet(song: &stepcraft_chart::Song, rate: f64, slop: f64) -> Vec<(f64, u8, bool)> {
    let mut x: u32 = 7;
    let mut rnd = || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(x >> 8) / f64::from(1 << 24) - 0.5
    };
    let mut out = Vec::new();
    for n in &song.charts[0].notes {
        if !n.kind.is_scored_step() || rnd() > 0.47 {
            continue;
        }
        let t = song.timing.time_at_row(n.row) + rnd() * slop * rate;
        out.push((t, n.column, true));
        let up = n
            .end_row
            .map_or(t + 0.06, |r| song.timing.time_at_row(r) + 0.05);
        out.push((up, n.column, false));
        if n.kind == NoteKind::Roll {
            out.push((t + 0.2, n.column, true));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

#[test]
fn the_server_judges_as_the_game_does() {
    let song = parse_ssc(&song()).unwrap();
    let c = &song.charts[0];
    let text = steps_text(&c.steps_type, &c.notes, song.timing.segments());
    let hashed = HashedChart::parse(&text).unwrap();
    for (rate, slop) in [(1.0, 0.05), (1.0, 0.25), (1.3, 0.15)] {
        let feet = feet(&song, rate, slop);
        let mut config = rules();
        config.windows = config.windows.scaled(rate);
        let mut game = PlayerSession::new(&c.notes, &song.timing, 4, &config);
        for &(t, column, down) in &feet {
            // Frames come between the presses.
            game.update(t - 0.004);
            if down {
                game.press(column, t);
            } else {
                game.release(column, t);
            }
        }
        game.update(1000.0);
        let play = Judged {
            rate,
            presses: presses(&song.timing, &hashed.timing, feet),
            detail: false,
        };
        let s = score(&hashed, &play).unwrap();
        let k = game.score.counts();
        assert_eq!(
            s.judgments,
            [k.marvelous, k.perfect, k.great, k.good, k.boo, k.miss]
        );
        assert_eq!((s.holds[0], s.mines_hit), (k.held, k.mines_hit));
        assert_eq!(s.max_combo, game.score.max_combo());
        let itg = game.score.by(Scoring::Itg);
        assert_eq!(s.grade, itg_grade(itg, s.failed));
        assert!((f64::from(s.score) / 1e4 - itg).abs() < 2e-4);
        assert!((f64::from(s.ex) / 1e4 - game.score.by(Scoring::Ex)).abs() < 2e-4);
        assert!((f64::from(s.ddr) / 1e4 - game.score.by(Scoring::Ddr)).abs() < 2e-3);
        assert_eq!(s.inner, k.inner);
        // In whole numbers, as the server worked out the plays from before.
        let [m, p, g, o, b, x] = s.judgments.map(i64::from);
        let (held, mines) = (i64::from(s.holds[0]), i64::from(s.mines_hit));
        let n = m + p + g + o + b + x + held + i64::from(s.holds[1]);
        let points = 5 * (m + held) + 4 * p + 2 * g - 6 * (b + mines) - 12 * x;
        assert_eq!(i64::from(s.score), points.max(0) * 1_000_000 / (5 * n));
        let tens = (m + p + held) * 100_000 + g * 60_000 + o * 20_000 - (p + g + o) * n;
        assert_eq!(i64::from(s.ddr), tens / n * 10);
        assert!(k.miss > 0 && k.held > 0, "{k:?}");
        let json = stepcraft_online::score_json(
            text.as_bytes(),
            serde_json::to_string(&play).unwrap().as_bytes(),
        );
        assert_eq!(json.unwrap(), serde_json::to_string(&s).unwrap());

        // Step by step: the same play, and nothing else about it changes.
        let detail = true;
        let mut long = score(&hashed, &Judged { detail, ..play }).unwrap();
        let d = long.detail.take().unwrap();
        assert_eq!(long, s);
        let of = |j: u8| d.steps.iter().filter(|x| x.2 == j).count() as u32;
        assert_eq!([0, 1, 2, 3, 4, 5].map(of), s.judgments);
        assert!(d.steps.iter().all(|x| x.1.is_none() == (x.2 == 5)));
        assert!(d.steps.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(d.steps.last().unwrap().0 <= s.length_ms);
        assert_eq!(d.steps.iter().map(|x| x.3).max(), Some(s.max_combo));
        assert_eq!(d.failed_at.is_some(), s.failed);
        assert!((d.life.last().unwrap().1 - game.life.life()).abs() < 1e-3);
    }
}

#[test]
fn nonsense_is_refused() {
    let chart = HashedChart::parse("dance-single\nB 0 120000\n1 48 0\n").unwrap();
    let play = |rate, presses| {
        score(
            &chart,
            &Judged {
                rate,
                presses,
                detail: false,
            },
        )
    };
    let best = play(1.0, vec![(50_000, 0, 1)]).unwrap();
    assert_eq!(
        (best.score, best.ddr, best.ex),
        (1_000_000, 1_000_000, 1_000_000)
    );
    assert_eq!(best.grade, "★★★★");
    assert_eq!(play(1.0, vec![]).unwrap().score, 0);
    assert!(play(f64::NAN, vec![]).is_err());
    assert!(play(9.0, vec![]).is_err());
    assert!(play(1.0, vec![(5, 0, 1), (4, 0, 0)]).is_err());
    assert!(play(1.0, vec![(5, 4, 1)]).is_err());
    assert!(play(1.0, vec![(5, 0, 2)]).is_err());
}
