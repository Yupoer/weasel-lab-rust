---
name: verify-key-handoff
description: Model-check (TLA+/TLC) the key handoff between the TSF thread and the pipe worker in rust/native-client (Client::request, Worker::run/call/prepare, Pipe::exchange) and its caller Shared::request in rust/native-tip/src/service.rs. Use before and after any change to request timeouts, the phase atom, Job/queue handling, pipe reset, or how the TIP reacts to RequestError — tests cannot reach the timing races this checks.
---

# Verify the key handoff

Every key the user types goes from the TSF thread (`Shared::request` → `Client::request`) to a worker thread (`Worker::run`) that writes it to the server pipe. The TSF thread waits at most `REQUEST_BUDGET` (120 ms). On timeout it races the worker on the request's `phase` atom (`PENDING` → `CANCELLED` vs. `PENDING` → `SUBMITTED`). The outcome decides what the user sees:

- `Unsent` → the TIP returns "not eaten", so **the application gets the key**.
- `Indeterminate` / `Rejected` → the TIP swallows the key, calls `client.reset()` and drops its composition.

`KeyHandoff.tla` models every interleaving of that race for N keys in a row, with every deadline check free to go either way, and checks:

| Property | Plain sentence | Harm if broken |
| --- | --- | --- |
| `NoDoubleInput` | A key the TIP let through to the application was never written to the engine. | The user gets the key twice: a raw `1` in the app *and* `ㄅ` in the engine's composition. |
| `SessionsInSync` | After the TIP drops its composition for a failed key, no later key is sent to the engine session that saw the failed one. | The engine keeps a composition the TIP threw away: ghost preedit, wrong candidates, or text committed from nowhere on the next key. |
| `TypeOK` | Sanity of the model's variables. | Modeling error only. |

## Run it

Java 17+ and TLC are needed. TLC (`tla2tools.jar` v1.7.4, SHA-256 `936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88`) lives in the gitignored `.audit/tla/`. If it is missing, get it (ask the user first: it is a download) and check the hash:

```powershell
New-Item -ItemType Directory -Force .audit/tla | Out-Null
Invoke-WebRequest https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar -OutFile .audit/tla/tla2tools.jar
(Get-FileHash .audit/tla/tla2tools.jar).Hash   # must equal the hash above
```

Check, from the repo root (about 3 s, ~273k distinct states). TLC resolves the spec only in the current directory, so it runs inside the skill folder and picks up `KeyHandoff.cfg` there:

```powershell
Push-Location .claude/skills/verify-key-handoff; java -XX:+UseParallelGC "-Dtlc2.tool.fp.FPSet.impl=tlc2.tool.fp.OffHeapDiskFPSet" -cp ../../../.audit/tla/tla2tools.jar tlc2.TLC -deadlock -workers auto -metadir "$env:TEMP/tlc-key-handoff-$([guid]::NewGuid())" KeyHandoff.tla; "exit=$LASTEXITCODE"; Pop-Location
```

Pass = `Model checking completed. No error has been found.`, `273187 distinct states found` and `exit=0`. A violation prints `Error: Invariant <name> is violated.` and a trace, with exit 12.

- `-deadlock` only turns off TLC's deadlock report: the model ends with the TSF thread idle after N keys, which TLC would otherwise call a deadlock.
- Keep the `OffHeapDiskFPSet` property. With TLC 1.7.4's default `MSBDiskFPSet`, about half the runs end with `TLC threw an unexpected exception … ArithmeticException: Division by zero` (exit 255) *after* the full search, in its end-of-run statistics, independent of the spec. Such a run proves nothing; rerun it.

Read every result with the pstack `/statechart` skill: on a violation it tells the shortest counterexample as plain steps; on a pass it draws how the handoff moves between states.

## Does my change touch this?

Covered code, confirmed against the model at **sync commit `43a84a4`**:

| Code | Model |
| --- | --- |
| `rust/native-client/src/lib.rs` `Client::request` (wait, `compare_exchange(PENDING, CANCELLED)`) | `Issue`, `CallerTimeout` |
| `Client::start`, `Client::reset`, `impl Drop for Queue` (sets `closed`) | `Issue` (new generation when queue is None), `Finish` (reset) |
| `Worker::run` (recv, `closed` check, `completion.send` failure → `pipe = None` if `SUBMITTED`) | `Recv`, `Deliver` |
| `Worker::call` (early `CANCELLED` check, error mapping), `Worker::prepare` | `Recv`, `Prepare`, `Complete` |
| `rust/native-client/src/pipe.rs` `Pipe::exchange` (deadline check, `submit()` before `TransactNamedPipe`, `CancelIoEx` + wait) | `Submit`, `Complete` |
| `rust/native-tip/src/service.rs` `Shared::request` (`Unsent` → not eaten, plus a `Disarm` notify that is out of scope; `Indeterminate`/`Rejected` → `client.reset()`, abort) | `Finish` |
| The server reading a written key whenever it likes, even after the client gave up | `Process` |

```powershell
git diff 43a84a4 -- rust/native-client/src/lib.rs rust/native-client/src/pipe.rs rust/native-tip/src/service.rs
```

If the diff touches any row above, re-read that code against its model action before trusting a pass. Each action's comment names the code it stands for; one action = one step that cannot be interleaved in the code (an atomic op, a channel op, or a single-thread stretch with no shared access).

## Real bug or modeling error?

When TLC reports a violation:

1. Run it through `/statechart` and map each step back to the code with the table above.
2. **Real bug** if every step is something the code can do: e.g. the TSF thread times out between the worker's `submit()` and `TransactNamedPipe`, and the code reports `Unsent` anyway. Report it with that step sequence in code terms. Do not weaken the invariant or the model to make it pass, and do not change product code unless the user asks.
3. **Modeling error** if a step is impossible in the code (e.g. the model lets the worker send a request the TSF thread never queued, or splits an atomic `compare_exchange` in two). Fix the model action, say what was wrong, rerun.

## Updating after an intended change

Mirror the code change in the matching action, keeping names from the code. Then prove the checks still bite: make a scratch copy of the spec with a known break and confirm TLC catches it. Breaks known to be caught at `43a84a4`:

- `Client::request` returns `Unsent` on every timeout (no `compare_exchange`) → `NoDoubleInput` fails.
- `Pipe::exchange` writes without `submit()` (sends a cancelled key) → `NoDoubleInput` fails.
- Both `client.reset()` in `Shared::request` *and* the worker's `pipe = None` on a failed `completion.send` removed → `SessionsInSync` fails. Removing only one of them still passes: they back each other up.

Move the sync commit (in this file) forward only after you confirmed every covered row describes the code at the new commit.

## What a pass does not cover

- Bounds: N = 4 keys in a row, up to 4 worker generations (`KeyHandoff.cfg`). Raise N to check longer runs; N = 5 costs more but is fine for a one-off.
- Out of the model: fire-and-forget `Job::Notify` (`Clear`, `Disarm`) and `Job::Warm`; `Client::start` failing (`CreateThread`) — both only return `Unsent` without writing; the server's own session handling; TSF edit sessions and `last_test` key pairing; peer authentication; DLL unload (`WORKERS`, `FreeLibraryAndExitThread`).
- Assumes the OS guarantees the model relies on: a message-mode `TransactNamedPipe` pairs one request with one reply, and after `CancelIoEx` + waiting `GetOverlappedResult`, the buffer is no longer used.
- No liveness claim (that every key eventually gets an answer); only the two safety properties above.
