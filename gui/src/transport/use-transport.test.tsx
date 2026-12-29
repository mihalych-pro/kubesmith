import { renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import type { Transport } from "@/transport/transport";
import { TransportProvider } from "@/transport/TransportProvider";
import { useTransport } from "@/transport/use-transport";

describe("useTransport", () => {
  it("returns the transport of the TransportProvider", () => {
    const transport: Transport = {
      appInfo: vi.fn(),
      workspaceSnapshot: vi.fn(),
      workspaceChanges: vi.fn(),
    };
    const wrapper = ({ children }: { children: ReactNode }) => (
      <TransportProvider transport={transport}>{children}</TransportProvider>
    );

    const { result } = renderHook(() => useTransport(), { wrapper });

    expect(result.current).toBe(transport);
  });

  it("throws outside a TransportProvider", () => {
    // React logs the error of a failed render. The log is not part of this test.
    const consoleError = vi.spyOn(console, "error").mockImplementation(() => undefined);

    expect(() => renderHook(() => useTransport())).toThrow(
      "useTransport must be called inside a TransportProvider",
    );

    consoleError.mockRestore();
  });
});
