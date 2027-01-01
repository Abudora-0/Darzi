# Darzi design

Darzi is Urdu for tailor. The app looks like a tailor's table: brown cloth, chalk, a marigold thread and a pair of deep green shears.

## Colors

All colors live in `src/styles/tokens.css`. The site has the same names in `site/style.css`. Never write a hex value in a component.

| Token | Light | Dark | Use |
| --- | --- | --- | --- |
| `--ink` | `#271A15` walnut | `#F0E7E0` | Text, and the fill of chosen tabs and buttons |
| `--ink-soft`, `--muted` | `#47362E`, `#5E5048` | `#D3C6BC`, `#B0A197` | Quieter text |
| `--ground` | `#D9E6E0` pale celadon | `#1E1613` | Window background |
| `--paper`, `--raised` | `#F7FAF7`, white | `#281D18`, `#33261F` | Panels, then fields and chosen cards on them |
| `--accent` | `#0B6A60` peacock | `#63C5B4` | Main buttons, chosen cards, focus, progress |
| `--cloth`, `--stage` | `#271A15`, `#160E0B` | `#130C0A`, `#0B0706` | The timeline and the space behind video, dark in both themes |
| `--thread` | `#FFB938` marigold | same | What is kept or done: segments, Copy badges, results |
| `--tint`, `--wave` | `#9BD0C2`, `#67B3A2` celadon | same | Waveform, markers, file tiles |
| `--record` | `#D8344B` | same | Recording only, never for errors or warnings |
| `--warn-*` | brick | brick | Failures and warnings |

- Marigold always means "this stays". Do not use it as decoration.
- Marigold is for fills. Text on it is `--on-thread`, and it is never text on a light background.
- Text on the accent is `--on-accent`. On cloth it is `--on-cloth`, `--on-dark` or `--on-dark-muted`.
- Do not use `--ink` as the fill of a large surface. It turns light in the dark theme. Use `--cloth`.
- Body text keeps a contrast of 4.5 or more in both themes.

## Logo

A disc cut at 55 degrees, slipped along the cut: walnut and peacock halves on a marigold square. Source: `public/logo.svg`. After a change run `node scripts/make-icons.mjs` and `python scripts/installer-art.py`.

## Type

- Gloock for names and large titles
- Familjen Grotesk for everything else
- Martian Mono for times, sizes and codecs

## Controls

- Every control is themed: dropdowns, number fields, checkboxes, sliders and scrollbars. No browser default is ever visible.
- Icon buttons have a label, keyboard focus is always visible, and motion stops when Windows asks for less of it.
