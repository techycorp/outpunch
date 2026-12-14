import sys

# The child-process tests send POSIX signals to, or block them in, a child that masks them per
# thread (pthread_sigmask), which Windows lacks; Ctrl-C and the GIL release on Windows are
# untested.
collect_ignore_glob = (
    ["**/test_run_sigint.py", "**/test_run_gil.py"] if sys.platform == "win32" else []
)
