/** The server of a fake `adb`: connects to the sockets that its apps listen on. */
import fs from "node:fs";
import net from "node:net";
import path from "node:path";

export async function serveAdb(root: string): Promise<{ port: number; close(): void }> {
  const server = net.createServer((socket) => {
    socket.on("error", () => {});
    let request = "";
    const read = (chunk: Buffer) => {
      request += String(chunk);
      for (;;) {
        const length = Number.parseInt(request.slice(0, 4), 16);
        if (!(request.length >= 4 + length)) return;
        const service = request.slice(4, 4 + length);
        request = request.slice(4 + length);
        const refuse = (why: string) => socket.end(`FAIL${why.length.toString(16).padStart(4, "0")}${why}`);
        const serial = /^host:transport:(.+)$/.exec(service)?.[1];
        if (serial) {
          if (!fs.readFileSync(path.join(root, "devices"), "utf8").includes(`${serial}\t`)) return void refuse(`device '${serial}' not found`);
          socket.write("OKAY");
          continue;
        }
        socket.off("data", read);
        const app = net.connect(path.join(root, service.slice("localabstract:".length)));
        app.on("error", () => refuse("closed"));
        app.on("connect", () => {
          socket.write("OKAY");
          socket.pipe(app).pipe(socket);
        });
        app.on("close", () => socket.destroy());
        socket.on("close", () => app.destroy());
        return;
      }
    };
    socket.on("data", read);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { port: (server.address() as net.AddressInfo).port, close: () => void server.close() };
}
