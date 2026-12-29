import { spawn } from "node:child_process";
import { once } from "node:events";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type texts from "../src/generated/ui-texts.json";

// Give each editor or storage test a separate owner and a temporary home.
export function createHost(language: keyof typeof texts = "en", readOnly = false) {
  const host = createEmptyHost();
  cpSync(new URL("./fixtures", import.meta.url), host.home, { recursive: true });
  writeFileSync(host.settings, readFileSync(host.settings, "utf8").replace("read_only = true", "read_only = " + String(readOnly))
    .replace('language = "en"', 'language = "' + language + '"'));
  return host;
}

export function createEmptyHost() {
  const home = mkdtempSync(join(tmpdir(), "kubesmith-storage-"));
  const settings = join(home, "browser-host-settings.toml");
  const binary = resolve("..", process.env.CARGO_TARGET_DIR ?? "target", "debug", process.platform === "win32" ? "kubesmith.exe" : "kubesmith");
  let child: ReturnType<typeof spawn> | undefined;
  async function stop() {
    if (child && child.exitCode === null && child.signalCode === null) {
      const exited = once(child, "exit");
      child.kill("SIGTERM");
      await exited;
    }
  }
  return {
    home,
    settings,
    async start() {
      await stop();
      const server = spawn(binary, ["--web", "--listen", "127.0.0.1:0", "--dir", join(home, "mounted")], {
        cwd: home,
        env: {
          ...process.env, HOME: home, USERPROFILE: home, KUBESMITH_CONFIG: settings,
          KUBECONFIG: join(home, "environment", "host-fixture-env.yaml"), XDG_CONFIG_HOME: join(home, "xdg"),
          XDG_CONFIG_DIRS: join(home, "xdg-system"), APPDATA: join(home, "appdata"), PROGRAMDATA: join(home, "programdata"),
        },
      });
      child = server;
      return new Promise<string>((resolve, reject) => {
        let output = "";
        server.on("error", reject);
        server.on("exit", () => reject(new Error("Server stopped before startup")));
        server.stdout.setEncoding("utf8").on("data", (chunk: string) => {
          output += chunk;
          const address = /listening on (http:\/\/127\.0\.0\.1:\d+)\s/.exec(output);
          if (address) resolve(address[1]);
        });
      });
    },
    async dispose() {
      await stop();
      rmSync(home, { recursive: true, force: true });
    },
  };
}
