# Darzi design

Darzi is Urdu for tailor. The app looks like a tailor's table: brown cloth, chalk, a marigold thread and a pair of deep green shears.

## Colors

All colors live in `src/styles/tokens.css`. The site has the same names in `site/style.css`. Never write a hex value in a component.

| Token | Value | Use |
| --- | --- | --- |
| `--ink` | `#271A15` walnut | Text, chosen tabs and buttons, the timeline |
| `--ink-deep` | `#160E0B` | Behind video |
| `--ink-soft`, `--muted` | `#47362E`, `#5E5048` | Quieter text |
| `--accent` | `#0B6A60` peacock | Main buttons, chosen cards, focus, progress |
| `--thread` | `#FFB938` marigold | What is kept or done: segments, Copy badges, results |
| `--tint`, `--wave` | `#9BD0C2`, `#67B3A2` celadon | Waveform, markers, file tiles |
| `--ground` | `#D9E6E0` pale celadon | Window background |
| `--paper` | `#F7FAF7` | Panels |
| `--record` | `#D8344B` | Recording only, never for errors or warnings |
| `--warn-*` | brick | Failures and warnings |

- Marigold always means "this stays". Do not use it as decoration.
- Marigold is for fills. Text on it is walnut, and it is never text on a light background.
- On walnut, use `--on-dark`, `--on-dark-muted`, `--on-dark-hover` and `--on-dark-line`.
- Body text keeps a contrast of 4.5 or more.

## Logo

A disc cut at 55 degrees, slipped along the cut: walnut and peacock halves on a marigold square. Source: `public/logo.svg`. After a change run `node scripts/make-icons.mjs` and `python scripts/installer-art.py`.

## Type

- Gloock for names and large titles
- Familjen Grotesk for everything else
- Martian Mono for times, sizes and codecs

## Controls

- Every control is themed: dropdowns, number fields, checkboxes, sliders and scrollbars. No browser default is ever visible.
- Icon buttons have a label, keyboard focus is always visible, and motion stops when Windows asks for less of it.
