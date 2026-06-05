import { defineConfig } from "vite";

const libSrc = new URL("../../src", import.meta.url).pathname;

export default defineConfig({
  resolve: {
    alias: {
      "@shade/viewport": libSrc,
    },
  },
});
