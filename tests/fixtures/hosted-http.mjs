// Fixture HTTP server for the hosted-relay e2e: answers every
// request with the headers it received (as JSON) and records them
// to a file, so the test can prove the executor injected the
// locally resolved header before dialing.
import { createServer } from "node:http";
import { appendFileSync } from "node:fs";

const port = Number(process.env.OB_TEST_PORT);
const out = process.env.OB_TEST_HEADERS_OUT;

const server = createServer((req, res) => {
  const chunks = [];
  req.on("data", (chunk) => chunks.push(chunk));
  req.on("end", () => {
    const record = {
      method: req.method,
      url: req.url,
      headers: req.headers,
      body: Buffer.concat(chunks).toString("utf8"),
    };
    if (out) appendFileSync(out, JSON.stringify(record) + "\n");
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(JSON.stringify({ seen: record.headers }));
  });
});
server.listen(port, "127.0.0.1");
