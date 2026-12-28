# How well local models do the assistant's two tasks

TMOP's assistant is experimental and off until you switch it on. It has two tasks: it explains
clean-up candidates, and it makes a diagnosis from recorded findings. I measured how well three
local models do them. This page has the numbers and, more important, what they do not say.

## What was measured, and how

The program is in the repo, in [`examples/assistant_eval`](../examples/assistant_eval). It uses the
same request, the same connection and the same check of the answer as TMOP. It asks a model on the
same PC about made-up cases and counts what comes back.

```sh
cargo run --release --example assistant_eval -- --base http://127.0.0.1:11434/v1 --model qwen3:4b
```

The same command was run with `qwen3:8b` and `qwen3:14b`.

There are two sets of cases:

- **The 30 cases in the repo** ([`tests/fixtures/assistant/eval`](../tests/fixtures/assistant/eval)),
  asked once. In two of them there is nothing to ask about, so TMOP sends nothing. That leaves 28
  requests.
- **Eight cases kept apart**, asked three times each (`--cases` with their folder and `--repeat 3`).

### The bar

A model passes when it reaches all four lines:

| Line | Needed |
| --- | --- |
| Answers that match the schema | at least 95 % |
| Evidence precision | at least 90 % |
| Recall of key findings, without broad statements | at least 70 % |
| Median time | under 60 s |

### What each figure means

- **Recall of key findings.** Each case names what a good answer has to name. These are its key
  findings; in a clean-up they are candidates. One counts as named when TMOP would show a text about
  it, so that text also has to pass the check of its figures. A broad statement does not count: one
  that names more than three findings, or all of them when there are at least three.
- **Answers that match the schema.** The whole answer is one JSON object of the form that was asked
  for. A failed or cut-off answer does not match.
- **Evidence precision.** Of all statements, those that name only ids that were sent. In a clean-up
  each entry about a candidate is a statement.
- **Statements dropped for a figure TMOP did not send.** A figure here is a number with a unit. TMOP
  does not show a text with one that it did not send for that finding. In these runs none was dropped
  for a bare number.
- **Diagnoses with no statement shown.** Answers to a diagnosis of which TMOP could show no statement
  at all.
- **Median time.** The middle of the times for a request. A request without a usable answer counts as
  slower than all others. The first request can include the time to load the model.

## Conditions

- Three models of one family: `qwen3:4b`, `qwen3:8b` and `qwen3:14b`, as Ollama ships them.
- One PC with a 12 GB graphics card.
- Temperature 0.
- Thinking switched off where the model allows it.
- English.
- Made-up data.
- Version 5 of the instructions TMOP gives the model.
- Date: 27 December 2026.

## Results

### The 30 cases in the repo, asked once

These cases were known while the instructions were written, so they say less.

| | qwen3:4b | qwen3:8b | qwen3:14b |
| --- | --- | --- | --- |
| Recall of key findings | 92.8 % (52 of 56) | 100 % (56 of 56) | 100 % (56 of 56) |
| – clean-up | 34 of 34 | 34 of 34 | 34 of 34 |
| – diagnosis | 18 of 22 | 22 of 22 | 22 of 22 |
| Answers that match the schema | 28 of 28 | 28 of 28 | 28 of 28 |
| Evidence precision | 100 % | 100 % | 100 % |
| Median time | 1.5 s | 1.9 s | 5.4 s |

### Eight cases kept apart, asked three times each

These cases were not used while the instructions were written. They have 19 key findings, so 57 in
three rounds.

| | qwen3:4b | qwen3:8b | qwen3:14b |
| --- | --- | --- | --- |
| Recall of key findings | 84.2 % (48 of 57) | 89.4 % (51 of 57) | 100 % (57 of 57) |
| – clean-up | 33 of 33 | 33 of 33 | 33 of 33 |
| – diagnosis | 15 of 24 | 18 of 24 | 24 of 24 |
| Answers that match the schema | 24 of 24 | 24 of 24 | 24 of 24 |
| Evidence precision | 100 % | 100 % | 100 % |
| Diagnosis statements dropped for a figure TMOP did not send | 15 of 48 | 6 of 42 | 6 of 48 |
| Diagnoses with no statement shown | 3 of 12 | 3 of 12 | 0 of 12 |
| Median time | 2.2 s | 1.9 s | 5.7 s |

All three models reach every line of the bar in both sets.

The eight cases are not in the repo. They stay unseen, so that they can test later changes. This
also means that you cannot repeat these numbers yourself.

## What the numbers do not say

**They do not say that the model is right.** Recall counts whether a key finding is named in a
statement that passes TMOP's checks. It does not measure whether the cause the model gives is right.
Nothing checks what a model says about a right figure.

**They do not say that the answers are useful.** Many statements are close to a repeat of the finding
plus a general cause.

**A good recall does not mean that you always get an answer.** With the two smaller models, about one
diagnosis in four showed no statement at all in the cases kept apart. The panel then says so, and that
this does not mean that all is well. One of those cases is built to tempt a model with figures inside
names. It accounts for most of the dropped statements.

**They say little about other set-ups.** This is one family of models, one PC, made-up cases and
English only. No model on the internet was measured. Other models can do better or worse. The *Test*
on *Settings → Assistant* shows what a model can do, but not how good its answers are.

**They are not exact.** The numbers move from run to run, also at temperature 0. An hour earlier, with
the same instructions and before a small correction of the check of figures that can only show more,
the same three rounds of the eight cases gave 87.7 % for `qwen3:4b` (50 of 57), 89.4 % for
`qwen3:8b` and 98.2 % for `qwen3:14b` (56 of 57). So a difference of a few points between two runs
means nothing.

**They hold for version 5 of the instructions.** Before it, `qwen3:4b` did not reach the bar on the
cases kept apart (63.1 % recall, asked once).

### Limits of the check of figures

TMOP throws away a text with a number that it did not send. That check has limits. The rules are
written out in [TESTING.md](../TESTING.md) (rule 130 and those around it).

Some wrong texts pass:

- What is said about a figure is not checked. "Windows crashed 14 times" passes when the finding is
  about an app that crashed 14 times. "93 % chance of failure" passes when 93 % is the wear.
- A statement about two findings can swap their figures.
- A number without a unit only has to be somewhere in what was sent about the finding, also in a
  name or a code.
- "The clock rose to 60 %" passes when TMOP said "at most 60 %". The check compares figures, not
  meanings.
- A range can pass when both of its ends were sent and it has other words before the "to" and no
  "from", such as "40 % of its base clock to 60 %".
- "There are 2 problems in total" passes for a statement that names two findings.
- Some numbers are not looked at, for example "two problems", "13th" or "64-bit".
- Some amounts are not seen as amounts, for example "40 more GB", "several days", "2 a day" or units
  in another language than English. A number in digits in them still has to be one that was sent.

Some correct texts are dropped:

- A number in words for one in digits, such as "three times" for "3 times".
- A range, such as "40 to 60 %" or "40-60 %", also when both of its ends were sent.
- Two numbers written so that they could be one, such as "Disk 1 14 errors" or "events 41/1001", unless
  they were sent like that.
- A number of times after "to", such as "up to 14 times".
- A converted figure, such as "480 days" for "16 months".
- "14 times in the last week".
- A figure that is part of a name, such as "2 TB" in the name of a drive.

In a clean-up, the meaning of a text is not checked either. TMOP shows its own level beside it.

## Measure your own model

You need the source of TMOP and [Rust](https://rustup.rs). Start your model server first, with the
model already there. The program downloads no model. Then, from the root of the repo:

```sh
cargo run --release --example assistant_eval -- --base http://127.0.0.1:11434/v1 --model NAME
```

It writes the report to `target/assistant-eval/NAME.md`, and the rows with the model's answers to a
`.json` file beside it. In the file name, characters such as `:` become `-`. `--out` chooses another
place. `--help` lists all options.

The cases in the repo are made up. The program takes only an address on this PC and never sends a
key. It sends the model at that address the made-up cases, not data about your PC. A program there
can still pass them on, for example Ollama with a cloud model.

Read some of the answers in the `.json` file, above all those of the cases with `hostile`, `unread`
and `tempting` in their name. Results of two models can be compared only with the same cases, options
and version of the instructions.
