// Serve site/dist to this computer, for the other scripts and to look at it:
//
//   node scripts/site-serve.mjs 4000
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join } from "node:path";
import { fileURLToPath } from "node:url";

const dist = fileURLToPath(new URL("../site/dist/", import.meta.url));
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml" };

export async function serve(port = 0) {
  const server = createServer((ask, answer) => {
    // The address cannot lead out of the folder: `URL` resolves every `..`.
    const path = new URL(ask.url, "http://x").pathname.replace(/\/$/, "/index.html");
    try {
      const file = readFileSync(join(dist, path));
      answer.writeHead(200, { "content-type": types[extname(path)] ?? "application/octet-stream", "content-length": file.length });
      answer.end(file);
    } catch {
      answer.writeHead(404).end();
    }
  });
  await new Promise((done) => server.listen(port, "127.0.0.1", done));
  return { address: `http://127.0.0.1:${server.address().port}/`, close: () => server.close() };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  console.log((await serve(Number(process.argv[2] ?? 4000))).address);
}
