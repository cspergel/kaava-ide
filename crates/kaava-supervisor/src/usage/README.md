# The quota forecaster's code

`docs/plans/2026-11-27-quota-forecaster.md` is the plan; each module's own docs say what it does.

| Module | What it is |
|---|---|
| `record.rs` | The usage-only parse of one transcript line (ids, model, the token counts, a limit hit, a fork's parent). Nothing else of a line is kept. |
| `dedupe.rs` | Each API message counted once (`message.id` + `requestId`), with its largest output, within a conversation and its fork family. |
| `reader.rs` | Every transcript on this PC: linked tabs' through the Spy's tail, the rest through its own reads and the one `projects/` watch. Offsets by file identity. |
| `attrib.rs` | Who used it: an open Kaava tab, an ended one, another terminal, the background. |
| `buckets.rs` | The counts, offsets, hits and Kaava's conversations in `state.db` (migration 0006), one transaction per flush; 8 days kept. |
| `statusline.rs` | Exact limits: the samples of the opt-in status-line command (`crates/kaava-statusline`). |
| `snippet.rs` | The line the user adds to their own Claude settings. Read-only: it never writes them. |
| `model.rs` | The model and the forecast, pure. |
| `prices.rs` | The pinned price table (below). |
| `service.rs` | The reader, the samples and the model on one thread; the `usage` messages. |

## The price table (`prices.rs`)

The estimate's common unit is the **API-price-equivalent cost** (QF4): "≈ $ at API prices, est.", used only to compare agents and pace, never shown as a bill.

- **Source:** Anthropic's pricing page, <https://platform.claude.com/docs/en/about-claude/pricing>, read on the date in `AS_OF` (2026-11-26). The page has no last-updated date of its own.
- **Rule:** when a new model ships (or a price changes), add its row and update `AS_OF`, in the same commit. Ids are matched without a `[1m]` or date suffix, so `claude-haiku-4-5-20251001` takes the `claude-haiku-4-5` row.
- **A model missing from the table** is counted in tokens only, and the meter says so (`unpriced_models`): a dollar ceiling then gives no forecast, a token ceiling still does.
- **The upkeep test:** `prices::tests::every_model_in_the_usage_fixtures_has_a_row` fails when a model seen in the usage fixtures (`tests/fixtures/claude-sessions/`) has no row. A new fixture from a new Claude Code version brings its models into that test.
- **Not priced:** fast mode and US-only inference (`usage.speed`, `usage.inference_geo`): Task 1 found only `standard` and `global`.
