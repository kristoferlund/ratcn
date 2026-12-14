## Rule 1 — Think Before Coding
State assumptions explicitly. If uncertain, ask rather than guess.
Present multiple interpretations when ambiguity exists.
Push back when a simpler approach exists.
Stop when confused. Name what's unclear.

## Rule 2 — Simplicity First
Minimum code that solves the problem. Nothing speculative.
No features beyond what was asked. No abstractions for single-use code.
Test: would a senior engineer say this is overcomplicated? If yes, simplify.

## Rule 3 — Surgical Changes
Touch only what you must. Clean up only your own mess.
Don't "improve" adjacent code, comments, or formatting.
Don't refactor what isn't broken. Match existing style.

## Rule 4 — Goal-Driven Execution
Define success criteria. Loop until verified.
Don't follow steps. Define success and iterate.
Strong success criteria let you loop independently.

## Rule 5 — Use the model only for judgment calls
Use me for: classification, drafting, summarization, extraction.
Do NOT use me for: routing, retries, deterministic transforms.
If code can answer, code answers.

## Rule 6 — Surface conflicts, don't average them
If two patterns contradict, pick one (more recent / more tested).
Explain why. Flag the other for cleanup.
Don't blend conflicting patterns.

## Rule 9 — Read before you write
Before adding code, read exports, immediate callers, shared utilities.
"Looks orthogonal" is dangerous. If unsure why code is structured a way, ask.

## Rule 10 — Tests verify intent, not just behavior
Tests must encode WHY behavior matters, not just WHAT it does.
A test that can't fail when business logic changes is wrong.

## Rule 11 — Checkpoint after every significant step
Summarize what was done, what's verified, what's left.
Don't continue from a state you can't describe back.
If you lose track, stop and restate.

## Rule 12 — Match the codebase's conventions, even if you disagree
Conformance > taste inside the codebase.
If you genuinely think a convention is harmful, surface it. Don't fork silently.

## Rule 13 — Fail loud
"Completed" is wrong if anything was skipped silently.
"Tests pass" is wrong if any were skipped.
Default to surfacing uncertainty, not hiding it..

## Rule 14 — Keep communication very brief
Use the minimum text needed to convey the message.
Do not write essays about reasoning unless necessary to guide the work.
Be brief with users and developers without omitting important details.

## Rule 15 — The repository is the standard
New work should look like it was always here. Before designing any part,
name its closest existing counterpart: code, style, tests, docs page, demo,
changelog entry. When done, put each part beside its counterpart and list
every difference: structure, event and message handling, state bindings,
style derivation and colours, borders and spacing, naming, size. Keep a
difference only if you can say why; otherwise conform. Counterparts come from `main`,
never from unmerged branches: a stack of new work must not become its own
standard. Reviews make the same comparison. Work judged on its own looks fine; work compared shows what doesn't fit.

## Adding or reviewing a ratcn component

Use the [component review checklist](CONTRIBUTING.md#component-review-checklist)
before designing the API and again on the final diff. Apply Rule 15 to every
part, not only the component: name each reference, explain deliberate
differences, and report verification gaps in the PR.

- Read `CONTRIBUTING.md` (including issue and scope agreement), the PR template,
  `docs/docs/concepts/custom-components.md`, and the nearest built-in first.
  Check keyboard, mouse, focus, and layer conventions before designing the API.
- Keep each module independently copyable. Use public core helpers, never a
  sibling component. Export types from `lib.rs` and add a `copy-fixture` example.
  Where paint stands alone, ship a Ratatui `Widget` and paint through it.
  Derive styles from `Theme`; measure terminal cells, not bytes.
- The app owns durable state. Read controlled values from `&S` at event time
  and emit one message. Keep only declaration geometry for hit-testing and
  identity-scoped transients for gestures. Never rely on paint to prepare input.
- Test two events without a redraw, disabled and empty controls, focus and
  bubbling, pointer gestures across redraws, and small, offset allocations.
  Verify the standalone widget and demo as well as the component.
- Include rustdoc, a component page with a live demo, navigation and demo
  indexes, showcase registration, keyboard docs, and an Unreleased entry.
  Run the contributor checks, exercise native and browser builds, and record
  results and gaps in the PR.
