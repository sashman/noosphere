# Visual language

Noosphere has one look: the console, the docs and the overview page share it.
It was settled when the console was built, and the console is the worked
example: when in doubt, do what it does. This page is the rule book for
anything new, a page, a diagram or a view.

## A record, not a dashboard

- **Rules and type, not boxes.** Sections are separated by a thin rule. No
  cards, panels, tiles or coloured callout boxes, and no accent bars down the
  side of anything.
- **Measures are sentences.** "Four of five plans reached nobody", not a big
  number in a tile.
- **Tables size to their content.** A table of numbers is as wide as its
  numbers, not the page.
- **Hover explains; the page stays plain.** Every mark, id, relative time,
  column header and status word may carry a tooltip with the full id, the
  exact time, or what a column measures. Nothing on the page depends on
  hovering. In the docs, a glossary term may be written
  `<dfn title="…">term</dfn>` the first time a page uses it.

## Colour means something

| Colour | Means | Token |
|---|---|---|
| Blue | traffic on the mesh: links, messages moving, a link in the text | `--signal` |
| Orange | what reached a person: a finding, a late finding included | `--finding` |
| Red | an error, and nothing else | `--crit` |
| Ink and slate | everything else, warnings included | `--ink`, `--ink2`, `--muted`, `--warn` |

Two fills mark a choice: a blue tint (`--sel`) for the selected thing, such as
a row, a door or the current page in the docs' sidebar; a grey fill
(`--press`) for a control that is on. Code is nearly monochrome: comments are
muted, strings take the blue, everything else is ink.

## Status is a word

A state is said in words, in bold slate, never with a colour or a symbol of
its own. Quiet outcomes are regular weight. The docs use three words, written
as `<strong class="st">…</strong>` at the start of a sentence or list item:

- <strong class="st">Not built.</strong> Designed, or planned, but not in a release.
- <strong class="st">Check.</strong> Something to verify before going on.
- <strong class="st">Limit.</strong> A known limit of what is built.

`cargo test -p noosphere-docs` refuses any other word, a symbol in place of one, or a GitHub-style
alert box.

## Type

- **Bricolage Grotesque** for display: page titles, the overview's headings.
- **IBM Plex Sans** for text, and for headings inside a page.
- **IBM Plex Mono** for code and ids only: commands, keys, file paths,
  participant ids. Never for labels or emphasis.

The fonts are served with the site (SIL Open Font License), so reading the
docs or opening the console asks no other site for anything.

## The mark and identity marks

- **The mark** is a dome (the work) under an arc (the layer over it), with a
  dot of first light for what reaches a person
  ([`design/mark.svg`](https://github.com/sashman/noosphere/blob/main/design/mark.svg)).
  In the console it is also the status light: a blue arc while the node
  talks, the orange dot when something needs you, a red dot for an error.
- **A person** is a round mark with their initial (two letters, set smaller,
  where initials collide); your own mark is filled.
- **The org node** is the mark's dome and arc, since it is the layer that
  passes plans on.
- **A machine** is the person's mark and the machine's name; **a front door**
  the person's mark and the door's name. In a sentence a machine reads as a
  possessive: "Cy's cloud".
- The same mark heads a lane in a sequence diagram, a door on the mesh and a
  name in every table. A node's own lane is a plain ring, so it never reads as
  a second copy of the door.

## Light and dark

Both follow the system setting; there is no theme picker. The dark surface is
the night tile, `#0f141c`. Every colour has a light and a dark value, chosen
together, not inverted.

## Diagrams

The diagrams in the concept pages and on the overview share one stylesheet
and one script (`docs/theme/figures.css`, `figures.js`), and each lives in a
fragment under `docs/theme/figures/` that a page includes. They follow the
rules above: dashed outlines for a factory's boundary, blue for traffic,
orange for what reaches a person, a figure title in small capitals over a
rule, controls as a row of plain buttons with the one that is on filled grey.
Examples use fictional people (Alice, Bob, Carol) and machines (laptop, desk,
cloud).

## Where the values live

[`docs/theme/tokens.css`](https://github.com/sashman/noosphere/blob/main/docs/theme/tokens.css)
holds every colour and font. The console (`design/console.html`) and the
overview (`design/index.html`) keep a copy each, so each stays a single file
with no build step; `cargo test -p noosphere-docs` fails if a copy drifts.
Change a value in all three at once.
