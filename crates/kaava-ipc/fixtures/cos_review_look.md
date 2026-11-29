# Spec review: settings-page (a sample of `reviews/spec.md`: docs/plans/2026-11-29-change-requests-and-mockups.md, §3.5 and "Decided 2026-11-29")

The Spec reviewer's file: prose, and one `kaava-review` block. Beside `findings` the block has the
`look` list (each screen of the goal's mockups: the newest shot against the current mockup, a
verdict and at most 12 notes) and `scores` (the look rubric, each criterion 1-5 with its reason: a
judgement). Both are additive: an older Kaava reads the block as before and ignores them. It holds,
on purpose: a close screen with two notes, a matching one, and one with no shot.

```kaava-review
{ "axis": "spec", "summary": "Themes close to the mockup; settings matches.", "findings": [],
  "look": [
    { "screen": "themes", "mockup": "mockups/2026-11-29-themes.png", "shot": "shots/themes.T05.20261129-1402.png", "verdict": "close",
      "notes": [
        { "severity": "medium", "area": "header", "text": "24 px gap in the mockup, 12 px built.", "ticket": "T05" },
        { "severity": "low", "area": "swatches", "text": "Square in the mockup, rounded built.", "ticket": "T05" }
      ] },
    { "screen": "settings", "mockup": "mockups/2026-11-28-settings.png", "shot": "shots/settings.na.20261128-1600.png", "verdict": "matches", "notes": [] },
    { "screen": "account-narrow", "mockup": "mockups/2026-11-28-account-narrow.html", "verdict": "no_shot", "notes": [] }
  ],
  "scores": [
    { "axis": "look", "screen": "themes", "criteria": [
      { "name": "layout", "score": 4, "reason": "Same regions and order." },
      { "name": "colour", "score": 5, "reason": "The tokens match." },
      { "name": "type", "score": 3, "reason": "Segoe UI instead of the mockup's serif (Q4)." },
      { "name": "spacing", "score": 4, "reason": "Header gap 12 px against 24 px." },
      { "name": "components", "score": 4, "reason": "Swatches rounded, square in the mockup." }
    ] }
  ] }
```
