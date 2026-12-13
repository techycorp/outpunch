import { configDefaults, defineConfig } from 'vitest/config';

const CLAIMS = 'tests/**/*.claim.test.ts';

// nmax needs Node 24 or later and ships no Windows build: there the claim files stay out of
// collection (never collected and skipped, which would read as a pass).
const nodeMajor = Number(process.versions.node.split('.')[0]);
const claimsRunHere = process.platform !== 'win32' && nodeMajor >= 24;

export default defineConfig({
  test: {
    coverage: {
      provider: 'v8',
      include: ['js/**'],
      reporter: ['text'],
    },
    projects: [
      {
        test: {
          name: 'fast',
          include: ['tests/**/*.test.ts'],
          exclude: [...configDefaults.exclude, ...(claimsRunHere ? [] : [CLAIMS])],
        },
      },
      {
        test: {
          name: 'real',
          include: [CLAIMS],
          env: { NMAX_REAL: '1' },
          allowOnly: false,
        },
      },
    ],
  },
});
