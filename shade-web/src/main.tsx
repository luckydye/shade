import { render } from "solid-js/web";
import "./main.css";
import { installCoordinationChannelFromTransport } from "shade-ui/src/bridge/channel";
import { setCoreMath } from "shade-ui/src/bridge/core";
import { setHostHooks } from "shade-ui/src/bridge/host";
import { setTransport } from "shade-ui/src/bridge/transport";
import initCore, * as core from "shade-wasm";
import { webHostHooks } from "./web-host-hooks";
import { createWorkerTransport } from "./worker-transport";

const root = document.getElementById("root");

if (!(root instanceof HTMLElement)) {
  throw new Error("root element not found");
}

async function bootstrap() {
  setTransport(createWorkerTransport());
  setHostHooks(webHostHooks);
  installCoordinationChannelFromTransport();
  // The UI thread runs the shared core's pure math (curves, crop) synchronously.
  await initCore();
  setCoreMath(core);

  const { default: App } = await import("shade-ui/src/App");
  render(() => <App />, root);
}

void bootstrap();
