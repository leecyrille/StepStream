//! A finished song for the online ranking (docs/ONLINE.md "Plays").

use serde_json::json;
use stepcraft_chart::{HashedChart, Note, NoteKind};
use stepcraft_config::PlayStyle;

use super::{GameplayScreen, Player};
use crate::app::Ctx;
use crate::online::Play;
use crate::playlog::PressKind;

/// Where a song that isn't ranked ended, or stopped being the level picked.
#[derive(Clone, Copy)]
struct End {
    /// Song time.
    t: f64,
    /// The player went out there.
    left: bool,
}

impl GameplayScreen {
    /// Sends the players' songs to be ranked, for those who are connected.
    /// One entry per player: the play's id, to follow it on Results.
    pub(super) fn send_online(
        &self,
        ctx: &mut Ctx,
        results: &[super::PlayerResult],
    ) -> Vec<Option<String>> {
        self.players
            .iter()
            .zip(results)
            .enumerate()
            .map(|(i, (p, r))| {
                ctx.online.account(&p.preset.name).filter(|a| a.ranks())?;
                if p.preset.guest()
                    || r.unsaved
                    || self.tempo.changed()
                    || p.dropped_to.is_some()
                    || !p.changes.is_empty()
                    || !p.replay.pauses.is_empty()
                {
                    return None;
                }
                let play = self.online_play(ctx, i, p, r.filed.key.side?, None)?;
                ctx.online.send_play(&p.preset.name, play)
            })
            .collect()
    }

    /// Why player `i`'s song wasn't sent, to say so on Results: Lee looked for
    /// a place on the wheel that a paused song never gets (Dec 28). `unsaved`
    /// songs say already that they don't count.
    pub(super) fn not_ranked(&self, ctx: &Ctx, i: usize, unsaved: bool) -> Option<&'static str> {
        let p = &self.players[i];
        if unsaved || !self.ranks(ctx, p) {
            return None;
        }
        if !p.replay.pauses.is_empty() {
            Some("PAUSED")
        } else if p.dropped_to.is_some() || !p.changes.is_empty() {
            Some("LEVEL CHANGED")
        } else if self.tempo.changed() {
            Some("SPEED CHANGED")
        } else {
            None
        }
    }

    /// Someone here would go on the leaderboards with this song.
    pub(super) fn ranks_someone(&self, ctx: &Ctx) -> bool {
        self.practice.is_none() && !self.autoplay && self.players.iter().any(|p| self.ranks(ctx, p))
    }

    fn ranks(&self, ctx: &Ctx, p: &Player) -> bool {
        let account = ctx.online.account(&p.preset.name);
        ctx.online.on()
            && !p.preset.guest()
            && !p.mods.changes_difficulty()
            && account.is_some_and(|a| a.ranks())
    }

    /// The songs that aren't ranked, for the people who made them: which
    /// steps trip players (docs/ONLINE.md "Songs that aren't ranked").
    /// `left`: the song time it was left at.
    pub(super) fn send_tries(
        &self,
        ctx: &mut Ctx,
        sides: &[(PlayStyle, Option<crate::pressed::Ask>)],
        left: Option<f64>,
    ) {
        for (i, p) in self.players.iter().enumerate() {
            let Some((side, None)) = sides.get(i) else {
                // Nobody knows yet what it was played on.
                continue;
            };
            if p.preset.guest()
                || !ctx.online.sends_tries(&p.preset.name)
                || p.mods.changes_difficulty()
                || !crate::speed::is_normal(self.tempo.start)
            {
                continue;
            }
            // From the first of these on it isn't this level at this speed.
            let ends = [
                p.replay.pauses.first().map(|x| x.t),
                p.dropped_at,
                p.changes.first().map(|x| x.t),
                self.tempo.changes.first().map(|x| x.t),
            ];
            let broken = ends.into_iter().flatten().reduce(f64::min);
            let end = match (broken, left) {
                (Some(t), _) => End { t, left: false },
                (None, Some(t)) => End { t, left: true },
                // To the end and in one go: ranked.
                (None, None) => continue,
            };
            if let Some(play) = self.online_play(ctx, i, p, *side, Some(end)) {
                ctx.online.send_try(&p.preset.name, play);
            }
        }
    }

    /// `end`: only up to there, and not to be ranked.
    fn online_play(
        &self,
        ctx: &Ctx,
        i: usize,
        p: &Player,
        side: PlayStyle,
        end: Option<End>,
    ) -> Option<Play> {
        let charts = &self.request.charts;
        let chart = charts.get(i).or(charts.first()).copied().unwrap_or(0);
        let texts = stepcraft_chart::song_file_texts(&self.meta.file)
            .map_err(|e| log::warn!("online: {e}"))
            .ok()?;
        let text = texts.get(chart)?;
        let hashed = HashedChart::parse(text)?;
        let columns = hashed.steps_type.columns()?;
        let back = turned_back(columns, &p.mods);
        // A level dropped to can have a timing of its own.
        let timing = self.simfile.charts.get(chart)?.timing(&self.simfile);
        let upto = end.map_or(f64::INFINITY, |e| e.t);
        // After a pause the song goes back a little.
        let before = p.replay.pauses.first().map_or(usize::MAX, |x| x.i);
        let presses = p.replay.presses.iter().take(before).filter_map(|x| {
            let down = match x.kind {
                PressKind::Down => true,
                PressKind::Up => false,
                _ => return None,
            };
            let column = back.get(usize::from(x.column)).copied()?;
            Some((x.t + x.late, column, down)).filter(|x| x.0 <= upto)
        });
        let judged = stepcraft_online::Judged {
            rate: self.tempo.start,
            presses: stepcraft_online::presses(timing, &hashed.timing, presses),
            detail: false,
        };
        let s = &self.meta.summary;
        // The level's own name ("Expert+"), where it has one.
        let named = s.charts.iter().find(|c| c.index == chart);
        let name = named.and_then(|c| c.own_name.as_deref());
        let about = json!({
            "steps": hashed.steps,
            "text": text,
            "title": s.title,
            "artist": s.artist,
            "difficulty": p.picked.0.as_str(),
            "name": name,
            "meter": p.picked.1,
        });
        if let Some(end) = end {
            if judged.presses.is_empty() {
                return None;
            }
            let until = stepcraft_online::on_hashed_time(timing, &hashed.timing, end.t);
            return Some(Play {
                body: json!({
                    "v": 1,
                    "chart": { "steps": hashed.steps },
                    "at": stepcraft_config::now_unix(),
                    "input": side.key(),
                    "rate": judged.rate,
                    "until": (until * stepcraft_online::UNITS).round() as i64,
                    "left": end.left,
                    "presses": judged.presses,
                }),
                chart: about,
            });
        }
        // The server will come to the same: a check of the whole path.
        match stepcraft_online::score(&hashed, &judged) {
            Ok(s) => log::info!(
                "{}: {:.2}% online, {:.2}% here",
                p.preset.name,
                f64::from(s.score) / 1e4,
                p.session.score.by(stepcraft_config::Scoring::Itg)
            ),
            Err(e) => {
                log::warn!("online: can't be ranked: {e}");
                return None;
            }
        }
        Some(Play {
            body: json!({
                "v": 1,
                "chart": { "steps": hashed.steps, "title": s.title, "artist": s.artist },
                "at": stepcraft_config::now_unix(),
                "input": side.key(),
                "speed": p.preset.speed_mod.to_string(),
                "mods": p.mods.summary(),
                "rate": judged.rate,
                "timing": ctx.store.settings().gameplay.timing.key(),
                "game": stepcraft_config::version_label(),
                "presses": judged.presses,
            }),
            chart: about,
        })
    }
}

/// Mirror, Left and Right only turn the chart: which panel of the chart as
/// written each panel stood for.
fn turned_back(columns: u8, mods: &stepcraft_config::Modifiers) -> Vec<u8> {
    let turn = stepcraft_config::Modifiers {
        turn: mods.turn,
        ..Default::default()
    };
    let mut back: Vec<u8> = (0..columns).collect();
    for from in 0..columns {
        let mut note = vec![Note {
            row: 0,
            column: from,
            kind: NoteKind::Tap,
            end_row: None,
        }];
        stepcraft_gameplay::mods::transform_notes(&mut note, columns, &turn, 0);
        if let Some(n) = note.first() {
            back[usize::from(n.column)] = from;
        }
    }
    back
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::mods::Turn;

    #[test]
    fn turned_charts_are_turned_back() {
        let of = |turn| {
            let m = stepcraft_config::Modifiers {
                turn,
                ..Default::default()
            };
            turned_back(4, &m)
        };
        assert_eq!(of(Turn::Off), [0, 1, 2, 3]);
        assert_eq!(of(Turn::Mirror), [3, 2, 1, 0]);
        // Left turns the chart so that the left panel shows its up notes.
        assert_eq!(of(Turn::Left), [2, 0, 3, 1]);
        assert_eq!(of(Turn::Right), [1, 3, 0, 2]);
    }
}
