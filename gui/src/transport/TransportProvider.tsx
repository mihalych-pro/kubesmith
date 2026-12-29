import type { ReactNode } from "react";
import type { Transport } from "@/transport/transport";
import { TransportContext } from "@/transport/transport-context";

interface TransportProviderProps {
  transport: Transport;
  children: ReactNode;
}

/** Gives the transport to all components below. `useTransport()` reads it. */
export function TransportProvider({ transport, children }: TransportProviderProps) {
  return <TransportContext value={transport}>{children}</TransportContext>;
}
