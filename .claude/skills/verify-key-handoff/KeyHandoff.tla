---------------------------- MODULE KeyHandoff ----------------------------
(* The key handoff between the TSF thread and the pipe worker in
   rust/native-client/src/lib.rs, as driven by Shared::request in
   rust/native-tip/src/service.rs.

   The TSF thread sends N key requests one after another. Each waits at most
   REQUEST_BUDGET; on timeout the thread races the worker on the request's
   phase atom. A request reported Unsent lets the key reach the application,
   so it must never have been written to the server. A request reported
   Indeterminate or Rejected makes the TIP drop its composition, so the
   engine session that saw it must never serve a later key.

   Time is not modelled: every deadline check may go either way at any step. *)
EXTENDS Naturals, Sequences

CONSTANTS N,       \* key requests issued by the TSF thread
          MaxGen   \* worker generations (one per Client::start); N suffices

Req  == 1..N
Gens == 1..MaxGen

VARIABLES
  cpc,       \* TSF thread: "idle" | "waiting" (blocked in answer.recv_timeout)
  r,         \* request the TSF thread is on (0 before the first)
  gen,       \* generation of Client.queue (0 = never started)
  phase,     \* phase[q]: the Arc<AtomicU8>: "pending" | "submitted" | "cancelled"
  outcome,   \* outcome[q]: Client::request result: "none"|"ok"|"unsent"|"indeterminate"|"rejected"
  inbox,     \* inbox[g]: the mpsc channel of worker generation g
  closed,    \* closed[g]: Queue dropped (Client::reset), Queue.closed set
  wpc,       \* worker g: "unstarted"|"recv"|"prepare"|"submit"|"inflight"|"deliver"|"exit"
  cur,       \* cur[g]: request worker g is handling
  res,       \* res[g]: ResultFrame worker g will send on its completion channel
  pipe,      \* pipe[g]: engine session of Worker.pipe (0 = None)
  sessions,  \* sessions opened so far (the server gives each pipe connection one)
  sentOn,    \* sentOn[q]: session request q was written to (0 = never written)
  processed  \* processed[q]: the engine handled q

vars == <<cpc, r, gen, phase, outcome, inbox, closed, wpc, cur, res, pipe,
          sessions, sentOn, processed>>

Init ==
  /\ cpc = "idle" /\ r = 0 /\ gen = 0
  /\ phase = [q \in Req |-> "pending"]
  /\ outcome = [q \in Req |-> "none"]
  /\ inbox = [g \in Gens |-> <<>>]
  /\ closed = [g \in Gens |-> FALSE]
  /\ wpc = [g \in Gens |-> "unstarted"]
  /\ cur = [g \in Gens |-> 0]
  /\ res = [g \in Gens |-> "none"]
  /\ pipe = [g \in Gens |-> 0]
  /\ sessions = 0
  /\ sentOn = [q \in Req |-> 0]
  /\ processed = [q \in Req |-> FALSE]

(* Shared::request after Client::request returns: Indeterminate and Rejected
   call client.reset(), which drops the Queue (Drop sets closed). *)
Finish(q, result) ==
  /\ outcome' = [outcome EXCEPT ![q] = result]
  /\ cpc' = "idle"
  /\ closed' = IF result \in {"indeterminate", "rejected"}
                 THEN [closed EXCEPT ![gen] = TRUE] ELSE closed

(* Client::request: Client::start makes a new worker when the queue is None,
   then sends Job::Call into its inbox. *)
Issue ==
  /\ cpc = "idle" /\ r < N
  /\ LET q == r + 1
         g == IF gen = 0 \/ closed[gen] THEN gen + 1 ELSE gen
     IN /\ g <= MaxGen
        /\ r' = q /\ gen' = g /\ cpc' = "waiting"
        /\ wpc' = IF g # gen THEN [wpc EXCEPT ![g] = "recv"] ELSE wpc
        /\ inbox' = [inbox EXCEPT ![g] = Append(@, q)]
  /\ UNCHANGED <<phase, outcome, closed, cur, res, pipe, sessions, sentOn, processed>>

(* Client::request: recv_timeout expired; compare_exchange(PENDING, CANCELLED). *)
CallerTimeout ==
  /\ cpc = "waiting"
  /\ IF phase[r] = "pending"
       THEN /\ phase' = [phase EXCEPT ![r] = "cancelled"]
            /\ Finish(r, "unsent")
       ELSE /\ UNCHANGED phase
            /\ Finish(r, "indeterminate")
  /\ UNCHANGED <<r, gen, inbox, wpc, cur, res, pipe, sessions, sentOn, processed>>

(* Worker::run: jobs.recv(), then the closed check; Worker::call checks CANCELLED. *)
Recv(g) ==
  /\ wpc[g] = "recv"
  /\ \/ /\ inbox[g] # <<>>
        /\ LET q == Head(inbox[g]) IN
           /\ inbox' = [inbox EXCEPT ![g] = Tail(@)]
           /\ IF closed[g]
                THEN UNCHANGED <<wpc, cur, res>> /\ wpc' = [wpc EXCEPT ![g] = "exit"]
                ELSE /\ cur' = [cur EXCEPT ![g] = q]
                     /\ IF phase[q] = "cancelled"
                          THEN /\ res' = [res EXCEPT ![g] = "unsent"]
                               /\ wpc' = [wpc EXCEPT ![g] = "deliver"]
                          ELSE /\ UNCHANGED res
                               /\ wpc' = [wpc EXCEPT ![g] = "prepare"]
     \/ /\ inbox[g] = <<>> /\ closed[g]          \* all senders dropped: recv() is Err
        /\ wpc' = [wpc EXCEPT ![g] = "exit"]
        /\ UNCHANGED <<inbox, cur, res>>
  /\ UNCHANGED <<cpc, r, gen, phase, outcome, closed, pipe, sessions, sentOn, processed>>

(* Worker::prepare: reuse the pipe, or open one and its session; failure is Unsent. *)
Prepare(g) ==
  /\ wpc[g] = "prepare"
  /\ IF pipe[g] # 0
       THEN /\ wpc' = [wpc EXCEPT ![g] = "submit"]
            /\ UNCHANGED <<pipe, sessions, res>>
       ELSE \/ /\ sessions' = sessions + 1
               /\ pipe' = [pipe EXCEPT ![g] = sessions + 1]
               /\ wpc' = [wpc EXCEPT ![g] = "submit"]
               /\ UNCHANGED res
            \/ /\ res' = [res EXCEPT ![g] = "unsent"]
               /\ wpc' = [wpc EXCEPT ![g] = "deliver"]
               /\ UNCHANGED <<pipe, sessions>>
  /\ UNCHANGED <<cpc, r, gen, phase, outcome, inbox, closed, cur, sentOn, processed>>

(* Pipe::exchange: deadline check, then submit() = compare_exchange(PENDING,
   SUBMITTED); only then TransactNamedPipe writes the key. *)
Submit(g) ==
  /\ wpc[g] = "submit"
  /\ LET q == cur[g] IN
     \/ /\ res' = [res EXCEPT ![g] = "unsent"]       \* Instant::now() >= deadline
        /\ wpc' = [wpc EXCEPT ![g] = "deliver"]
        /\ UNCHANGED <<phase, sentOn>>
     \/ IF phase[q] = "pending"
          THEN /\ phase' = [phase EXCEPT ![q] = "submitted"]
               /\ sentOn' = [sentOn EXCEPT ![q] = pipe[g]]
               /\ wpc' = [wpc EXCEPT ![g] = "inflight"]
               /\ UNCHANGED res
          ELSE /\ res' = [res EXCEPT ![g] = "unsent"]
               /\ wpc' = [wpc EXCEPT ![g] = "deliver"]
               /\ UNCHANGED <<phase, sentOn>>
  /\ UNCHANGED <<cpc, r, gen, outcome, inbox, closed, cur, pipe, sessions, processed>>

(* The server reads a written key at any time, even after the client gave up. *)
Process(q) ==
  /\ sentOn[q] # 0 /\ ~processed[q]
  /\ processed' = [processed EXCEPT ![q] = TRUE]
  /\ UNCHANGED <<cpc, r, gen, phase, outcome, inbox, closed, wpc, cur, res, pipe,
                 sessions, sentOn>>

(* Worker::call after exchange: Reply::Input is Ok, Reply::Error drops the
   pipe; a timeout (CancelIoEx, then wait) is Err and drops the pipe. *)
Complete(g) ==
  /\ wpc[g] = "inflight"
  /\ \/ /\ processed[cur[g]]
        /\ res' = [res EXCEPT ![g] = "ok"]
        /\ UNCHANGED pipe
     \/ /\ processed[cur[g]]
        /\ res' = [res EXCEPT ![g] = "rejected"]
        /\ pipe' = [pipe EXCEPT ![g] = 0]
     \/ /\ res' = [res EXCEPT ![g] = "indeterminate"]
        /\ pipe' = [pipe EXCEPT ![g] = 0]
  /\ wpc' = [wpc EXCEPT ![g] = "deliver"]
  /\ UNCHANGED <<cpc, r, gen, phase, outcome, inbox, closed, cur, sessions, sentOn, processed>>

(* Worker::run: completion.send on the rendezvous channel. It succeeds only
   while the TSF thread still waits for this request; otherwise the send fails
   and a SUBMITTED request drops the pipe. *)
Deliver(g) ==
  /\ wpc[g] = "deliver"
  /\ wpc' = [wpc EXCEPT ![g] = "recv"]
  /\ IF cpc = "waiting" /\ r = cur[g]
       THEN /\ Finish(r, res[g])
            /\ UNCHANGED pipe
       ELSE /\ pipe' = IF phase[cur[g]] = "submitted"
                         THEN [pipe EXCEPT ![g] = 0] ELSE pipe
            /\ UNCHANGED <<cpc, outcome, closed>>
  /\ UNCHANGED <<r, gen, phase, inbox, cur, res, sessions, sentOn, processed>>

Next ==
  \/ Issue \/ CallerTimeout
  \/ \E g \in Gens : Recv(g) \/ Prepare(g) \/ Submit(g) \/ Complete(g) \/ Deliver(g)
  \/ \E q \in Req : Process(q)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
(* A key the TIP let through to the application never reached the engine. *)
NoDoubleInput ==
  \A q \in Req : outcome[q] = "unsent" => sentOn[q] = 0

(* After the TIP drops its composition for a failed key, no later key goes to
   the engine session that saw the failed one. *)
SessionsInSync ==
  \A q1, q2 \in Req :
    (q1 < q2 /\ sentOn[q1] # 0 /\ sentOn[q2] # 0
     /\ outcome[q1] \in {"unsent", "indeterminate", "rejected"})
      => sentOn[q2] # sentOn[q1]

TypeOK ==
  /\ cpc \in {"idle", "waiting"} /\ r \in 0..N /\ gen \in 0..MaxGen
  /\ \A q \in Req : phase[q] \in {"pending", "submitted", "cancelled"}
  /\ \A g \in Gens : pipe[g] \in 0..sessions
=============================================================================
