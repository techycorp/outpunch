import sys

# nmax is a Unix-only dev dependency, not installed on Windows. Claim files stay out of
# collection there rather than being skipped: a skipped claim would read as green.
collect_ignore_glob = ["test_claim_*.py", "**/test_claim_*.py"] if sys.platform == "win32" else []
