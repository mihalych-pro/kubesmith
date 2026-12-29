import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "@/app/App";
import { installContextMenuGuard } from "@/app/context-menu";
import { createTransport, TransportProvider } from "@/transport";
import "@/index.css";

const rootElement = document.getElementById("root");
if (rootElement === null) {
  throw new Error("index.html has no element with the id 'root'");
}

const root = createRoot(rootElement);
void createTransport().then((transport) => {
  installContextMenuGuard(transport.host);
  root.render(
    <StrictMode>
      <TransportProvider transport={transport}>
        <App />
      </TransportProvider>
    </StrictMode>,
  );
});
