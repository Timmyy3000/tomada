#!/usr/bin/env node
// `npx tomada`: the engine as an MCP server, and the commands round it. Nothing here runs when the package is installed.
import { main } from "./lib/main.js";

main(process.argv.slice(2)).then(
  (code) => {
    process.exitCode = code;
  },
  (e) => {
    console.error(`tomada: ${e.message}`);
    process.exitCode = 1;
  },
);
