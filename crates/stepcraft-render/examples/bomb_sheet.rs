//! Draws StepStream's bomb and its blast into one PNG, over every built-in
//! note skin, to look at while working on `bomb.rs`, and prints what a
//! screen full of bombs costs to draw:
//! `cargo run -p stepcraft-render --example bomb_sheet -- OUT.png`.

use stepcraft_render::*;

const SIZE: f32 = 118.0;

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "bombs.png".into());
    let mut r = Renderer::new_headless(RenderConfig {
        clear_color: Color::hex(0x0A0A10),
        ..RenderConfig::default()
    })
    .expect("headless renderer");
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let cyber = skin::SkinImages::load(&skin::cyber_dir_in(&assets), &[], None, skin::TILE)
        .expect("assets/noteskins/cyber");
    let cyber = NoteSkin::Textured(r.install_skin(cyber));
    let skins = [cyber, NoteSkin::Flat, NoteSkin::Classic];

    r.request_screenshot();
    let mut frame = r.begin_frame();
    for (k, skin) in skins.into_iter().enumerate() {
        // A field with steps of every colour and bombs between them.
        let x0 = 90.0 + k as f32 * 640.0;
        let mut lanes: Vec<LaneView> = (0..4)
            .map(|c| LaneView::new(x0 + c as f32 * SIZE, dance_rotation(c)))
            .collect();
        lanes[1].blast = Some(0.06);
        let notes: Vec<NoteView> = (0..28)
            .map(|i| {
                let y = 250.0 + (i / 4) as f32 * 78.0;
                let mut n = NoteView::tap(i as u8 % 4, y, Quant::ALL[i % 9]);
                if (i * 7 + i / 4) % 3 == 0 {
                    n.kind = NoteKind::Mine;
                }
                n
            })
            .collect();
        draw(&mut frame, &lanes, &notes, 110.0, skin, 0.1);
    }
    // Its glow through a beat, then a blast from start to end.
    for i in 0..8 {
        let lane = [LaneView {
            alpha: 0.0,
            ..LaneView::new(100.0 + i as f32 * 130.0, 0.0)
        }];
        let mut n = NoteView::tap(0, 880.0, Quant::Q4);
        n.kind = NoteKind::Mine;
        draw(&mut frame, &lane, &[n], 880.0, cyber, i as f32 / 8.0);
    }
    for (i, age) in [0.0, 0.05, 0.12, 0.2, 0.3, 0.4].into_iter().enumerate() {
        let lane = [LaneView {
            blast: Some(age),
            ..LaneView::new(1180.0 + i as f32 * 128.0, 0.0)
        }];
        draw(&mut frame, &lane, &[], 860.0, cyber, 0.5);
    }
    frame.end().expect("frame");
    r.take_screenshot()
        .expect("picture")
        .save_png(&out)
        .expect("png");
}

fn draw(
    frame: &mut Frame<'_>,
    lanes: &[LaneView],
    notes: &[NoteView],
    receptor_y: f32,
    skin: NoteSkin,
    beat: f32,
) {
    frame.notefield(&NotefieldView {
        lanes,
        receptor_y,
        note_size: SIZE,
        notes,
        beat_pulse: 0.0,
        beat,
        alpha: 1.0,
        skin,
        accent: Color::hex(0xEC008C),
        hold_path: &[],
    });
}
