import { configDefaults, defineConfig } from 'vitest/config';

export default defineConfig({
  test: {
    exclude: [...configDefaults.exclude, 'tests/claims/**'],
    coverage: {
      provider: 'v8',
      include: ['js/**'],
      reporter: ['text'],
    },
  },
});
