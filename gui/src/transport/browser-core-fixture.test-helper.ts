/// <reference types="node" />
import { readFile } from "node:fs/promises";
import { fireEvent } from "@testing-library/react";
import initialize from "@/generated/browser-core/kubesmith_browser_core";
import type { createBrowserOnlyTransport } from "./browser-only";

export async function loadBrowserCore() {
  const bytes = await readFile("src/generated/browser-core/kubesmith_browser_core_bg.wasm");
  await initialize({ module_or_path: bytes });
}

export const token = "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.eyJleHAiOjEwMDB9.c2ln";
export const config = `apiVersion: v1
kind: Config
clusters:
- name: west
  cluster: {server: https://west.invalid}
users:
- name: test-user
  user: {token: ${token}}
contexts:
- name: dev
  context: {cluster: west, user: test-user}
current-context: dev
`;

export async function upload(transport: ReturnType<typeof createBrowserOnlyTransport>, text = config, name = "west.yaml") {
  const { workspaceId } = await transport.workspaceSnapshot();
  const signal = new AbortController().signal;
  const selection = transport.transfers.pick(signal);
  fireEvent.change(document.querySelector('input[type="file"]')!, { target: { files: [new File([text], name)] } });
  const id = await (await selection)!.upload(0, workspaceId, signal);
  return transport.transfers.admitted(id, signal);
}
