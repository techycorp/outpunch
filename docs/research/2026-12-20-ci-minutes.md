# What CI would cost if the repo went private, 2026-12-20

A dated estimate, as it was written when the slow tiers moved to the weekly workflow. How the tiers run now is in
[testing.md](../testing.md#tiers).

The repo is public, so GitHub-hosted runner minutes are free and cost nothing today. If it goes private (free plan: 2,000 minutes a month, macOS counted 10x, Windows 2x), the estimates are: per-change CI about 70 raw minutes for a run of every suite, about 30 on average, so 20 runs a month is about 600; the weekly run about 53 Linux, 68 Windows-weighted and 500 macOS-weighted minutes, about 620, so 2,700 a month. Then macOS would have to drop to monthly or a smaller matrix. These are estimates, not measurements: check the first runs' billed time and correct them here.
