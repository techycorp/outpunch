# Open questions

## Host logging, Ruby step (merged to master; all resolved)

### Q1. `Process.daemon` and the Ruby log queue — resolved: a

Problem: `Process.daemon` forks without calling `Process._fork`, so a daemonized process keeps the
old log queue with no drain thread; once a logger is set, native events are dropped.

- a) accept it; it is noted in the extension's module comment
- b) hook `Process.daemon` and reset the queue after it returns

Decision: a. Self-daemonizing Ruby servers are legacy (Puma 5+ removed daemonize); deployments use
a process supervisor or a container.

### Q2. Order of Ruby-side events relative to native events — resolved: a

Problem: the Rails error and Rack stall events are written on the request thread, so they keep
Rails' request-id tag; their order relative to the core's events (written by the drain thread) is
not guaranteed.

- a) accept: keep the request-id tag, lose strict ordering
- b) queue them with native events: keep ordering, lose the request-id tag

Decision: a. No binding guarantees this order: Python and Node also deliver native events
through a queue (a drain thread, a threadsafe function), while host-side events are written
directly.

### Q3. A stalled client is logged twice — resolved: a

Problem: the extension logs a stall when the outgoing queue is not drained, and Rack logs one when
the socket write times out. They are different detection points.

- a) keep both and document both in `docs/logging.md`
- b) drop one

Decision: a. Turning off the extension's check under Rack was tried and dropped: on Puma
terminating TLS itself, Rack's write timeout never fires, so a stalled client would queue requests
in memory without bound. See Limitations in `docs/logging.md`.
