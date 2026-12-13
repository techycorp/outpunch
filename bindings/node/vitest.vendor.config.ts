import { defineConfig } from 'vitest/config';

export default defineConfig({
  test: {
    include: ['tests/claims/**/*.test.ts'],
  },
});
