"""Source claims behind run()'s signal check (bindings/python/src/lib.rs, `run` and
`until_signalled`).

Relied on by: run() spawns the client on the tokio runtime and, inside PyO3's Python::detach,
block_on's a loop that every 100 ms attaches to Python and calls Python::check_signals. When that
returns an error (KeyboardInterrupt from the default SIGINT handler), it aborts the client task,
awaits it, and returns the error to Python. Each fact it needs from PyO3 and tokio is one claim
below, quoted from the subject's own source at the version Cargo.lock pins.

Our own tests (tests/integration/test_run_sigint.py, and the Rust tests of until_signalled in
src/lib_tests.rs) run these subjects for real but are not claim tests: they have no wrong world
per clause, so they aren't these facts' evidence."""

from __future__ import annotations

import nmax

PYO3_SHA = "2b392c8500673520066486f6098cbf2316211ff6"  # tag v0.28.2
PYO3_MARKER = f"https://github.com/PyO3/pyo3/blob/{PYO3_SHA}/src/marker.rs"
PYO3_STATE = f"https://github.com/PyO3/pyo3/blob/{PYO3_SHA}/src/internal/state.rs"
TOKIO_SHA = "0273e45ead199dac7725faee1e3dc35a9c8753ab"  # tag tokio-1.50.0
TOKIO_RUNTIME = f"https://github.com/tokio-rs/tokio/blob/{TOKIO_SHA}/tokio/src/runtime/runtime.rs"
TOKIO_TASK = f"https://github.com/tokio-rs/tokio/blob/{TOKIO_SHA}/tokio/src/task/mod.rs"

pyo3_check_signals = nmax.source(
    "pyo3_check_signals",
    about="cargo:pyo3",
    statement=(
        "PyO3's Python::check_signals lets the interpreter handle pending signals, invoking "
        "their Python handlers, and returns Err if a handler raises; SIGINT's handler raises "
        "KeyboardInterrupt by default; called from a non-main thread it does nothing and "
        "returns Ok"
    ),
    scope="PyO3's doc comment on Python::check_signals, at the v0.28.2 tag",
    version=nmax.exact(PYO3_SHA),
    sources=[
        {
            "url": PYO3_MARKER,
            "quote": "Lets the Python interpreter check and handle any pending signals.",
        },
        {
            "url": PYO3_MARKER,
            "quote": "corresponding signal handlers registered in Python (if any).",
        },
        {
            "url": PYO3_MARKER,
            "quote": (
                "Returns `Err(`[`PyErr`](crate::PyErr)`)` if any signal handler raises an "
                "exception."
            ),
        },
        {
            "url": PYO3_MARKER,
            "quote": (
                "These signals include `SIGINT` (normally raised by CTRL + C), which by default "
                "raises"
            ),
        },
        {
            "url": PYO3_MARKER,
            "quote": (
                "`KeyboardInterrupt`. For this reason it is good practice to call this function "
                "regularly"
            ),
        },
        {
            "url": PYO3_MARKER,
            "quote": (
                "If the function is called from a non-main thread, or under a non-main Python "
                "interpreter,"
            ),
        },
        {
            "url": PYO3_MARKER,
            "quote": "it does nothing yet still returns `Ok(())`.",
        },
    ],
)

pyo3_attach_inside_detach = nmax.source(
    "pyo3_attach_inside_detach",
    about="cargo:pyo3",
    statement=(
        "PyO3's own test calls Python::attach inside Python::detach's closure, on the same "
        "thread, and asserts the thread is attached there"
    ),
    scope="PyO3's test_detach in src/internal/state.rs, at the v0.28.2 tag",
    version=nmax.exact(PYO3_SHA),
    sources=[
        {"url": PYO3_STATE, "quote": "fn test_detach() {"},
        {
            "url": PYO3_STATE,
            "quote": (
                "py.detach(move || { assert!(!thread_is_attached()); "
                "Python::attach(|_| assert!(thread_is_attached()));"
            ),
        },
    ],
)

tokio_block_on_current_thread = nmax.source(
    "tokio_block_on_current_thread",
    about="cargo:tokio",
    statement="tokio's Runtime::block_on runs the given future on the current thread",
    scope="tokio's doc comment on Runtime::block_on, at the tokio-1.50.0 tag",
    version=nmax.exact(TOKIO_SHA),
    sources=[
        {
            "url": TOKIO_RUNTIME,
            "quote": "This runs the given future on the current thread, blocking until it is",
        },
    ],
)

tokio_abort_then_await = nmax.source(
    "tokio_abort_then_await",
    about="cargo:tokio",
    statement=(
        "when tokio shuts down an aborted task, all its local variables are destroyed by "
        "running their destructors, and awaiting its JoinHandle waits for that cancellation to "
        "complete"
    ),
    scope="tokio's task module docs (Cancellation), at the tokio-1.50.0 tag",
    version=nmax.exact(TOKIO_SHA),
    sources=[
        {
            "url": TOKIO_TASK,
            "quote": "All local variables are destroyed by running their destructor.",
        },
        {
            "url": TOKIO_TASK,
            "quote": "for cancellation to complete, wait for the task to finish by awaiting the",
        },
    ],
)
