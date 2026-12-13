"""Source claims behind run()'s signal check (bindings/python/src/lib.rs, `run` and
`until_signalled`).

Relied on by: on the main thread, run() spawns the client on the tokio runtime and, inside PyO3's
Python::detach, block_on's a loop that every 100 ms attaches to Python and calls
Python::check_signals; a wait for the GIL there only delays the check, because the client runs on
the runtime's worker threads. When the check returns an error (KeyboardInterrupt from the default
SIGINT handler), it aborts the client task, awaits it (the connection is closed by then, and the
client's JoinSet of forwarded requests is dropped, which aborts them without waiting), and returns
the error to Python. Off the main thread it makes no checks; whether it is on the main thread is
decided by `threading.main_thread() is threading.current_thread()` (is_main_thread). Each fact it
needs from CPython, PyO3, pyo3-async-runtimes and tokio is one claim below, quoted from the
subject's own source at a pinned version, or an assumption where no quote covers it.

Our own tests (tests/integration/test_run_sigint.py, and the Rust tests of until_signalled in
src/lib_tests.rs) run these subjects for real but are not claim tests: they have no wrong world
per clause, so they aren't these facts' evidence."""

from __future__ import annotations

import nmax

CPYTHON_SHA = "cbc944f4bc59639a444dd971c737788ba2283a91"  # tag v3.13.16
CPYTHON = f"https://github.com/python/cpython/blob/{CPYTHON_SHA}"
PYO3_SHA = "2b392c8500673520066486f6098cbf2316211ff6"  # tag v0.28.2
PYO3_MARKER = f"https://github.com/PyO3/pyo3/blob/{PYO3_SHA}/src/marker.rs"
PYO3_STATE = f"https://github.com/PyO3/pyo3/blob/{PYO3_SHA}/src/internal/state.rs"
ASYNC_RUNTIMES_SHA = "6320af5dcb62e5b4d1556fdb5ed81fb06a4fadf0"  # tag v0.28.0
ASYNC_RUNTIMES_TOKIO = (
    f"https://github.com/PyO3/pyo3-async-runtimes/blob/{ASYNC_RUNTIMES_SHA}/src/tokio.rs"
)
TOKIO_SHA = "0273e45ead199dac7725faee1e3dc35a9c8753ab"  # tag tokio-1.50.0
TOKIO_RUNTIME = f"https://github.com/tokio-rs/tokio/blob/{TOKIO_SHA}/tokio/src/runtime/runtime.rs"
TOKIO_TASK = f"https://github.com/tokio-rs/tokio/blob/{TOKIO_SHA}/tokio/src/task/mod.rs"
TOKIO_JOIN_SET = (
    f"https://github.com/tokio-rs/tokio/blob/{TOKIO_SHA}/tokio/src/task/join_set.rs"
)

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

async_runtimes_multi_thread = nmax.source(
    "async_runtimes_multi_thread",
    about="cargo:pyo3-async-runtimes",
    statement=(
        "pyo3-async-runtimes' get_runtime builds its tokio runtime from TOKIO_BUILDER, which by "
        "default is Builder::new_multi_thread()"
    ),
    scope=(
        "pyo3-async-runtimes' src/tokio.rs at the v0.28.0 tag; the binding never calls its init "
        "functions, which replace the builder or the runtime"
    ),
    version=nmax.exact(ASYNC_RUNTIMES_SHA),
    sources=[
        {"url": ASYNC_RUNTIMES_TOKIO, "quote": "let rt = TOKIO_BUILDER"},
        {
            "url": ASYNC_RUNTIMES_TOKIO,
            "quote": (
                "static TOKIO_BUILDER: Lazy<Mutex<Builder>> = "
                "Lazy::new(|| Mutex::new(multi_thread()));"
            ),
        },
        {"url": ASYNC_RUNTIMES_TOKIO, "quote": "let mut builder = Builder::new_multi_thread();"},
    ],
)

tokio_join_set_drop_aborts = nmax.source(
    "tokio_join_set_drop_aborts",
    about="cargo:tokio",
    statement="when a tokio JoinSet is dropped, all its tasks are immediately aborted",
    scope="tokio's JoinSet docs, at the tokio-1.50.0 tag",
    version=nmax.exact(TOKIO_SHA),
    sources=[
        {
            "url": TOKIO_JOIN_SET,
            "quote": (
                "When the `JoinSet` is dropped, all tasks in the `JoinSet` are immediately aborted."
            ),
        },
    ],
)

main_thread_before_3_13 = nmax.assumption(
    "main_thread_before_3_13",
    about="cpython:threading",
    statement=(
        "on CPython 3.10 to 3.12 and 3.14, threading.main_thread() is threading.current_thread() "
        "exactly on the thread where PyErr_CheckSignals handles signals; on 3.10 to 3.12 this "
        "assumes threading is first imported on that thread"
    ),
    context=(
        "Read from Lib/threading.py at the tags v3.10.19, v3.11.14, v3.12.12 and v3.14.2, "
        "2026-12-13: on 3.10 to 3.12, _MainThread.__init__ calls self._set_ident(), the ident of "
        "the thread that first imports threading (normally the main thread, not always); on "
        "3.14 it sets self._ident = _get_main_thread_ident(), as 3.13 does "
        "(main_thread_is_the_signal_thread). The C side (PyErr_CheckSignals, _Py_IsMainThread) "
        "was read only at 3.13.16"
    ),
)

main_thread_is_the_signal_thread = nmax.source(
    "main_thread_is_the_signal_thread",
    about="cpython:threading",
    statement=(
        "in CPython 3.13 on POSIX, threading.main_thread() is the Thread registered under "
        "_PyRuntime.main_thread, current_thread() is the Thread registered under the calling "
        "thread's ident, and PyErr_CheckSignals handles signals only where "
        "PyThread_get_thread_ident() equals _PyRuntime.main_thread (in the main interpreter), "
        "that ident being the same thread ident cast to unsigned long"
    ),
    scope=(
        "CPython's source at the v3.13.16 tag: Lib/threading.py, Modules/_threadmodule.c, "
        "Python/thread_pthread.h, Include/internal/pycore_pystate.h, Modules/signalmodule.c; "
        "not after os.fork, which resets the main thread"
    ),
    version=nmax.exact(CPYTHON_SHA),
    depends_on=[main_thread_before_3_13],
    sources=[
        {"url": f"{CPYTHON}/Lib/threading.py", "quote": "_main_thread = _MainThread()"},
        {"url": f"{CPYTHON}/Lib/threading.py", "quote": "return _main_thread"},
        {
            "url": f"{CPYTHON}/Lib/threading.py",
            "quote": (
                "self._ident = _get_main_thread_ident() "
                "self._handle = _make_thread_handle(self._ident) "
                "if _HAVE_THREAD_NATIVE_ID: self._set_native_id() "
                "with _active_limbo_lock: _active[self._ident] = self"
            ),
        },
        {"url": f"{CPYTHON}/Lib/threading.py", "quote": "get_ident = _thread.get_ident"},
        {"url": f"{CPYTHON}/Lib/threading.py", "quote": "return _active[get_ident()]"},
        {
            "url": f"{CPYTHON}/Modules/_threadmodule.c",
            "quote": "return PyLong_FromUnsignedLongLong(_PyRuntime.main_thread);",
        },
        {
            "url": f"{CPYTHON}/Modules/_threadmodule.c",
            "quote": (
                "thread_get_ident(PyObject *self, PyObject *Py_UNUSED(ignored)) "
                "{ PyThread_ident_t ident = PyThread_get_thread_ident_ex();"
            ),
        },
        {
            "url": f"{CPYTHON}/Python/thread_pthread.h",
            "quote": "return (unsigned long) PyThread_get_thread_ident_ex();",
        },
        {
            "url": f"{CPYTHON}/Include/internal/pycore_pystate.h",
            "quote": "unsigned long thread = PyThread_get_thread_ident();",
        },
        {
            "url": f"{CPYTHON}/Include/internal/pycore_pystate.h",
            "quote": "return (thread == _PyRuntime.main_thread);",
        },
        {
            "url": f"{CPYTHON}/Include/internal/pycore_pystate.h",
            "quote": "return (_Py_IsMainThread() && _Py_IsMainInterpreter(interp));",
        },
        {
            "url": f"{CPYTHON}/Modules/signalmodule.c",
            "quote": (
                "if (!_Py_ThreadCanHandleSignals(tstate->interp)) { return 0; } "
                "return _PyErr_CheckSignalsTstate(tstate);"
            ),
        },
    ],
)
