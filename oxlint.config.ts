import cloudflare from '@cloudflare/oxlint-config'
import { defineConfig } from 'oxlint'

export default defineConfig({
  ...cloudflare,
  // Build output: the driver is bundled into the Rust binary from here.
  ignorePatterns: [...cloudflare.ignorePatterns, 'src/driver.js', 'demo/dist/**', '.tunner/**', 'target/**'],
  overrides: [
    ...(cloudflare.overrides ?? []),
    {
      // clock.ts replaces native methods and calls the originals with an explicit `this`.
      files: ['web/clock.ts'],
      rules: { 'typescript/unbound-method': 'off' },
    },
  ],
})
