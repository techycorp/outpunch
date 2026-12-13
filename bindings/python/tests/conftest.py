import sys

# nmax is a Unix-only dev dependency, not installed on Windows. Claim files stay out of
# collection there rather than being skipped: a skipped claim would read as green. The SIGINT
# tests send POSIX signals to a child that blocks them per thread (pthread_sigmask), which Windows
# lacks; Ctrl-C on Windows is untested.
collect_ignore_glob = (
    ["test_claim_*.py", "**/test_claim_*.py", "**/test_run_sigint.py"]
    if sys.platform == "win32"
    else []
)
