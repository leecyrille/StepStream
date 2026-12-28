# fontdue for StepStream

[fontdue](https://github.com/mooman219/fontdue) 0.9.5 by Joe Cumbo (MIT, Apache
2.0 or Zlib) with one change: it works out a letter's outline the first time
the letter is needed, not every outline of the font when the font is loaded.
Our eight fonts took 31 MB and some 40 ms at the start, for a few hundred
letters that are ever drawn; a system font with Chinese or Japanese took
hundreds. What it draws is the same, bit for bit.

The changed parts of `src/font.rs` are marked "StepStream". The `layout` module,
the `parallel` feature and ligatures, which the game does not use, are left out.
