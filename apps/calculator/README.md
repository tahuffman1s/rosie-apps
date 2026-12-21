# Calculator

A calculator drawn for e-ink, with basic and scientific keys. App id `eros.calculator`, no
permissions, no network: everything is on the reader.

![Basic keys](../../docs/screenshots/calculator-typing.png)
![Scientific keys](../../docs/screenshots/calculator-scientific.png)

## Using it

- **The display.** While you type, the expression is shown large and its value underneath
  (`= 1,399.5`), so the answer is there before `=`. After `=` the answer is large and the
  expression above it. A long expression gets smaller to fit; past the smallest size its start
  is cut off ("…"), and the end you are typing stays in view.
- **Basic** (4 by 5 keys): digits, `+ − × ÷`, `%`, `±`, `C` and ⌫. **Scientific** (5 by 8)
  adds `sin cos tan` and their inverses, `ln log`, `eˣ 10ˣ`, `x² √x xʸ x! 1/x`, parentheses,
  `π`, `e` and `Ans`, and a Deg/Rad switch for the angles. The choice is kept.
- **Precedence** is the usual one: `1+2×3` is 7, `2^3^2` is 512, `−2^2` is −4. Values side by
  side multiply first (`2π`, `3(4+1)`, `2sin(30)`; `1÷2π` is `1÷(2π)`). Parentheses left open
  are closed at `=`: `sin(30` is fine.
- **Per cent** works as on a desk calculator: `200+10%` is 220 and `200−10%` is 180 (the per
  cent is of what comes before); `200×10%` is 20, and `50%` alone is 0.5.
- **After `=`** a digit, function or constant starts a new calculation; a sign (`+ − × ÷ ^`,
  `%`, `!`, `x²`, `±`) goes on from the answer, written `Ans`. ⌫ after `=` brings the
  expression back to change it.
- **⌫** takes back one key (`sin(` as a whole); hold it to clear everything. `±` changes the
  sign of the last number or parenthesis group (`3−5` becomes `3+5`).
- **Answers** have 12 significant digits, the whole part grouped by threes; numbers past
  10¹² or under 10⁻⁶ are shown with a power of ten (`1.55112100433 × 10²⁵`). Angles in
  degrees are exact at whole quarter turns (`sin(180)` is 0, `tan(90)` has no answer), and
  sums of decimals are exact decimals (`0.1+0.2−0.3` is 0, `1234567.89−1234567` is 0.89).
- **Errors** say what went wrong under the expression (Cannot divide by zero, No real answer,
  Too large to work out, The expression is not finished) until the next key.
- **History** (the clock at the top right): the last 100 calculations, newest first, eight to
  a page (the page keys turn them). Tap one to put its answer into the calculator: it starts a
  new expression, or goes in after a sign or an open parenthesis. "Clear history" asks first;
  the last answer (`Ans`) is kept.
- **A USB keyboard** types digits and `+ - * / ^ ( ) ! % .` (also `x` for ×, `,` for the
  point, `p` for π, `e`); Enter or `=` gives the answer, Backspace takes back a key, Delete
  or Esc clears (Esc with nothing typed goes back as usual). The device's Enter key is `=`.
- Back and the X leave (from the history, they go back to the calculator); Home leaves. The
  expression, the answer, the history and the settings are kept in
  `app-data/eros.calculator/state.json`.

## Code

`src/eval.rs` reads and works out an expression (a recursive-descent parser over the signs
the keys write; `f64` arithmetic), `src/format.rs` writes numbers, `src/calc.rs` is what each
key does to the expression (kept as the pieces the keys wrote, so ⌫ undoes one key), and
`src/store.rs` keeps the state. These have unit tests and no UI. `src/ui/` has the screens and
two widgets drawn by hand: the keypad, which shares out all the room it has between equal
keys, and the display.

```
cargo test -p rosie-calculator
ROSIE_PLATFORM=sim ROSIE_SIM_SCRIPT=apps/calculator/sim/scientific.txt ROSIE_SIM_OUT=out.png \
  CALCULATOR_DEMO=scientific cargo run -p rosie-calculator
```

`tests/ui.rs` drives the app with scripted taps, long presses and a USB keyboard. The scripts
in `sim/` make the screenshots in `docs/screenshots/calculator-*.png`: each names its scene in
its first line (`CALCULATOR_DEMO=<scene>`, scenes in `src/ui/demo.rs`); `sim/keys.txt` taps a
sum on the keys of a fresh calculator.
