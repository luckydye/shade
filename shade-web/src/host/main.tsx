import { render } from "solid-js/web";
import "./main.css";
import { installCoordinationChannelFromTransport } from "../ui/bridge/channel";
import { setCoreMath } from "../ui/bridge/core";
import { setHostHooks } from "../ui/bridge/host";
import { setTransport } from "../ui/bridge/transport";
import initCore, * as core from "../wasm/shade_wasm.js";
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

  const { default: App } = await import("../ui/App");
  render(() => <App />, root);
}

void bootstrap();
