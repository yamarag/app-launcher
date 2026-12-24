import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    environment: "node",
    // tests/scripts/ はフックとスクリプトのテスト、tests/template/ は雛形自身のテスト
    include: ["tests/**/*.test.ts"],
  },
});
