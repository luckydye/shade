import { defineConfig } from "vite";

// Resolve "@shade/viewport" to the library source two directories up so the
// example always runs against the live source (no build step required).
const libSrc = new URL("../../src", import.meta.url).pathname;

export default defineConfig({
  resolve: {
    alias: {
      "@shade/viewport": libSrc,
    },
  },
});
