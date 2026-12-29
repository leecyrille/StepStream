# preset-costs.csv

The reference cost of every preset in the Cream of the Crop pack: mean GPU
time per frame in milliseconds at 960x540, measured with OpenGL timer
queries after 5 warm-up frames over 20 frames of a synthetic beat.

Measured on an NVIDIA RTX 2080 Ti on 2026-12-24 with projectM 4.2 (the commit in
`packaging/projectm/build.sh`, Visual C++ build) and
`stepcraft visualizer-bench --size 960x540 --warmup 5 --frames 20`: the mean of two
runs. Measure again when that commit changes, and bump `COST_TABLE` in `quality.rs`.

Other machines scale it by their own factor (the benchmark the game offers
on first run, or what it learns while showing presets); see
`crates/stepcraft/src/visualizer/quality.rs` for how it is used.

What it showed (9,795 presets): median 0.36 ms, 90th percentile 0.9 ms,
99th 9.6 ms, worst 32.2 ms. 2.2% of the presets go over a 60 fps budget
(a third of the frame, 5.6 ms); 0.3% go over twice that. With projectM 4.1.8 it was
9.7% and 1.1%, and all presets together took 2.3 times as long.

# lessons.txt

The presets behind the training lessons, by name, in three kinds. The file explains its
format; the rules are in docs/SPEC.md "Behind the lessons". Chosen on 2026-12-26 from pictures of about 960
of the pack's presets, then 65 of them watched for 10 s each. Left out: anything that jumped in
brightness, was nearly white, cost over 1.2 ms in the table above, or had a rude name.

# presets

Presets drawn for StepStream, under the game's MIT licence. They stay out of the usual rotation: a song asks for one by
name (docs/SPEC.md "Presets a song asks for"). Edit the `.milk` files directly: the `warp_`
shader draws the 3D scene over the fading last frame, the `comp_` shader adds the glow. In the scene, `train` is loop work:
call it in one loop only, or the first load takes seconds longer. projectM falls back to a plain picture without a word if a shader has an
error, so look at the result. `flat` is one word to avoid as a variable name: it is reserved in GLSL.

`Black ship` and `Cthulhu` are for The Last Watch of the Emma. They light and bend the pictures in `presets/textures`, which
were rendered from sculptures made for StepStream by code in Blender (same MIT licence). Every picture holds values, not colours: `_light` is
light from the left, the right and above (for the ship: from behind, lightning, its lamps), as square roots; `_shape` is outline,
depth and the glow of the eyes (for the ship: outline, nearness to it, haze of its lamps); `stepstream_tentacle` is the slope of
the skin along ten half-widths of an arm. `mid`, `bass`, `treb` and `vol` are names projectM has taken in shaders.

`Dragon wakes`, `Dragon fight` and `Dragon falls` are for Beowulf's Last Fight: the same two shaders in all three, only the
moves in `per_frame` differ, so change a shader in all three files. Their pictures are `stepstream_dragon_...`, made the same way. `_light` is light from
behind, light of a fire in front and below, and the glow of the throat, as square roots; `_shape` is outline, depth (from the side:
nearness to it) and the teeth, which stay pale; `wing` is outline, light on the bones and how thin the skin is. The side pictures hold two parts, the head with the neck and, bottom left, the jaw, which the shader turns by itself.
The fed-back picture holds heat, light and hue (up to 0.6 from blood red to ember, 1 for teeth) instead of colours, so the comp shader has to be there.

Look at a dark preset in a real song, not only by itself: the game shows it at about a third of its light, behind panels.
`// Light in songs: 2.2` in the file asks for more (1 to 2.5).
