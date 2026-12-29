import { render, screen } from "@testing-library/react";
import type { AppInfo } from "@bindings/AppInfo";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import { App } from "@/app/App";
import { type Transport, TransportError, TransportProvider } from "@/transport";

/**
 * Renders `App` with a fake transport whose `appInfo()` returns the given promise.
 * Returns the mock of `appInfo`.
 */
function renderApp(appInfo: () => Promise<AppInfo>) {
  const appInfoMock = vi.fn(appInfo);
  const transport: Transport = {
    appInfo: appInfoMock,
    workspaceSnapshot: vi.fn(() => new Promise<WorkspaceSnapshotDto>(() => undefined)),
    workspaceChanges: vi.fn(),
  };
  render(
    <TransportProvider transport={transport}>
      <App />
    </TransportProvider>,
  );
  return appInfoMock;
}

describe("App", () => {
  it("shows the version from the transport", async () => {
    const appInfo = renderApp(() => Promise.resolve({ name: "kubesmith", version: "9.9.9" }));

    expect(await screen.findByText("9.9.9")).toBeInTheDocument();
    expect(screen.queryByText("…")).not.toBeInTheDocument();
    expect(appInfo).toHaveBeenCalledOnce();
  });

  it("uses the shared brand asset and keeps the product name as text", () => {
    renderApp(() => new Promise<AppInfo>(() => undefined));

    const image = screen.getByAltText("");
    expect(image).toHaveAttribute("src", "/branding/kubesmith-icon.png");
    expect(image).toHaveAttribute("alt", "");
    expect(screen.getByRole("heading", { name: "Kubesmith" })).toBeInTheDocument();
  });

  it("shows an ellipsis while the call is pending", () => {
    renderApp(() => new Promise<AppInfo>(() => undefined));

    const version = screen.getByText("…");
    expect(version).toHaveAttribute("aria-busy", "true");
  });

  it("shows a dash when the call fails", async () => {
    renderApp(() =>
      Promise.reject(new TransportError({ kind: "internal", message: "Failed to fetch" })),
    );

    const version = await screen.findByText("—");
    expect(version).toHaveAttribute("aria-busy", "false");
    expect(screen.queryByText("…")).not.toBeInTheDocument();
  });
});
