import { use } from "react";
import type { Transport } from "@/transport/transport";
import { TransportContext } from "@/transport/transport-context";

/** Returns the transport of the nearest `TransportProvider`. Throws when there is none. */
export function useTransport(): Transport {
  const transport = use(TransportContext);
  if (transport === null) {
    throw new Error("useTransport must be called inside a TransportProvider");
  }
  return transport;
}
