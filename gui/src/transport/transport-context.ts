import { createContext } from "react";
import type { Transport } from "@/transport/transport";

/** Holds the transport of the application. `null` means that no provider is above. */
export const TransportContext = createContext<Transport | null>(null);
