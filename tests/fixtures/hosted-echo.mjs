// The hosted echo server: announces itself, then every stdin line
// answers on stdout as {"echo": <parsed line>}. It stands in for
// any stdio MCP server in the bridge test — the executor relays
// bytes and never parses. The interval keeps the process alive
// independently of stdin state so a relay failure is visible as
// missing echoes, never as a silently dead process.
import { createInterface } from "node:readline";

process.stdout.write(JSON.stringify({ ready: true }) + "\n");
setInterval(() => {}, 1000);

const rl = createInterface({ input: process.stdin });
rl.on("line", (line) => {
  let echo;
  try {
    echo = JSON.parse(line);
  } catch {
    echo = line;
  }
  process.stdout.write(JSON.stringify({ echo }) + "\n");
});
