import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { createHttpTransport } from "@/transport/http";
import type { ContextCommands } from "@/transport/transport";
import { UiTextProvider } from "@/i18n/UiTextProvider";
import { diskFile, entry, records, snapshot } from "@/test/workspace-fixtures";
import { WorkspaceShell } from "../WorkspaceShell";
import { createClusterClient } from "../clusters/cluster-client";

function setup(browserOnly: boolean) {
  const first = diskFile("1", "first.yaml");
  const second = diskFile("2", "second.yaml");
  const publication = snapshot(records(first, second));
  publication.mode = "browser";
  for (const document of publication.documents) document.origin = { kind: "uploaded" };
  const doc = first.document;
  const subject = { id: doc.id, revision: doc.revision };
  const context = entry(doc, "context", 0, "context-1");
  const detail = vi.fn<ContextCommands["detail"]>().mockResolvedValue({
    subject, editable: true, namespaceAvailable: true, canSetCurrent: false,
    relation: {
      entry: context, namespace: "old", findings: [],
      server: { name: "server-1", state: { kind: "resolved", entry: entry(doc, "cluster", 0, "server-1").id } },
      user: { name: "user-1", state: { kind: "resolved", entry: entry(doc, "user", 0, "user-1").id } },
    },
  });
  const api = createHttpTransport();
  const apply = vi.fn<ContextCommands["apply"]>().mockResolvedValue({
    kind: "refused", message: "Invalid fixture", field: "namespace", reason: "invalid",
  });
  const client = createClusterClient(api.clusters, vi.fn(), undefined, { ...api.contexts!, detail, apply });
  render(<UiTextProvider language="en">
    <WorkspaceShell clusters={client} desktop={false} browserOnly={browserOnly} product="Kubesmith"
      retry={() => {}} state={{ snapshot: publication, status: "ready", selectionGeneration: 1 }} />
  </UiTextProvider>);
  fireEvent.click(screen.getByRole("tab", { name: "Contexts" }));
  fireEvent.click(screen.getByRole("button", { name: "context-1" }));
  return { apply, subject, context };
}

it.each([true, false])("guards and applies drafts in the selected document (offline: %s)", async (offline) => {
  const { apply, subject, context } = setup(offline);
  const namespace = await screen.findByLabelText("Namespace");
  expect(screen.queryAllByText("Shared edits and history")).toHaveLength(offline ? 0 : 1);
  expect(namespace).toHaveValue("old");
  fireEvent.change(namespace, { target: { value: "testing" } });
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(namespace).toHaveValue("old");
  fireEvent.change(namespace, { target: { value: "new" } });
  fireEvent.click(screen.getByRole("button", { name: "second.yaml" }));
  fireEvent.click(screen.getByRole("button", { name: "Stay" }));
  expect(namespace).toHaveValue("new");
  fireEvent.click(screen.getByRole("button", { name: "Apply" }));
  await waitFor(() => expect(apply).toHaveBeenCalledWith({
    subject, target: { kind: "existing", entry: context.id },
    draft: { name: null, server: null, user: null, namespace: { kind: "set", value: "new" } },
  }));
  expect(await screen.findByRole("alert")).toHaveTextContent("Invalid fixture");
  fireEvent.click(screen.getByRole("button", { name: "second.yaml" }));
  fireEvent.click(screen.getByRole("button", { name: "Discard draft" }));
  expect(screen.queryByLabelText("Namespace")).toBeNull();
  expect(screen.getByRole("button", { name: "context-2" })).toBeVisible();
  expect(screen.queryByRole("button", { name: "context-1" })).toBeNull();
});
