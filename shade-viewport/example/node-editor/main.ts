import {
  buildTransform,
  createViewportControls,
  createWorldOverlayLayer,
  drawWorldGrid,
  screenToWorld,
  type FitReference,
  type ScreenSize,
  type ViewportCamera,
} from "@shade/viewport";

type PortKind = "input" | "output";

interface GraphNode {
  id: string;
  title: string;
  kind: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

interface GraphEdge {
  id: string;
  from: string;
  to: string;
}

interface DragState {
  nodeId: string;
  pointerId: number;
  startPointer: { x: number; y: number };
  startNode: { x: number; y: number };
}

interface PendingConnection {
  from: string;
  toPointer: { x: number; y: number };
}

const FIT_REFERENCE: FitReference = { x: -1000, y: -700, width: 2000, height: 1400 };
const NODE_W = 220;
const NODE_H = 124;
const PORT_Y = 81;

const viewport = document.getElementById("viewport")!;
const gridCanvas = document.getElementById("grid") as HTMLCanvasElement;
const gridCtx = gridCanvas.getContext("2d")!;
const addBtn = document.getElementById("add") as HTMLButtonElement;
const connectBtn = document.getElementById("connect") as HTMLButtonElement;
const fitBtn = document.getElementById("fit") as HTMLButtonElement;
const deleteBtn = document.getElementById("delete") as HTMLButtonElement;
const statusEl = document.getElementById("status")!;

let screen: ScreenSize = { width: window.innerWidth, height: window.innerHeight };
let camera: ViewportCamera = { centerX: 0, centerY: 0, zoom: 1 };
let mode: "idle" | "placing" | "connecting" = "idle";
let selectedNodeId: string | null = "node-2";
let activeDrag: DragState | null = null;
let pendingConnection: PendingConnection | null = null;
let nextNodeNumber = 4;
let dpr = window.devicePixelRatio || 1;
const colorSchemeQuery = window.matchMedia("(prefers-color-scheme: dark)");

const nodes = new Map<string, GraphNode>([
  [
    "node-1",
    { id: "node-1", title: "Image Input", kind: "Source", x: -520, y: -160, width: NODE_W, height: NODE_H },
  ],
  [
    "node-2",
    { id: "node-2", title: "Color Grade", kind: "Process", x: -120, y: -40, width: NODE_W, height: NODE_H },
  ],
  [
    "node-3",
    { id: "node-3", title: "Preview Output", kind: "Output", x: 300, y: -120, width: NODE_W, height: NODE_H },
  ],
]);
let edges: GraphEdge[] = [
  { id: "edge-1", from: "node-1", to: "node-2" },
  { id: "edge-2", from: "node-2", to: "node-3" },
];

const overlay = createWorldOverlayLayer(document, { className: "world-layer" });
viewport.appendChild(overlay.root);

const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
svg.classList.add("edge-layer");
overlay.content.appendChild(svg);

const nodeElements = new Map<string, HTMLElement>();

function transform() {
  return buildTransform(camera, screen, FIT_REFERENCE);
}

function pointerWorld(e: PointerEvent | MouseEvent) {
  return screenToWorld(e.clientX, e.clientY, transform());
}

function portPosition(node: GraphNode, port: PortKind) {
  return {
    x: port === "input" ? node.x : node.x + node.width,
    y: node.y + PORT_Y,
  };
}

function edgePath(from: { x: number; y: number }, to: { x: number; y: number }) {
  const tension = Math.max(90, Math.abs(to.x - from.x) * 0.5);
  return `M ${from.x} ${from.y} C ${from.x + tension} ${from.y}, ${to.x - tension} ${to.y}, ${to.x} ${to.y}`;
}

function cssVar(name: string) {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

function setMode(nextMode: typeof mode) {
  mode = nextMode;
  if (mode !== "connecting") pendingConnection = null;
  addBtn.setAttribute("aria-pressed", String(mode === "placing"));
  connectBtn.setAttribute("aria-pressed", String(mode === "connecting"));
  render();
}

function addNodeAt(point: { x: number; y: number }) {
  const id = `node-${nextNodeNumber++}`;
  nodes.set(id, {
    id,
    title: `Node ${nextNodeNumber - 1}`,
    kind: "Custom",
    x: point.x - NODE_W / 2,
    y: point.y - NODE_H / 2,
    width: NODE_W,
    height: NODE_H,
  });
  selectedNodeId = id;
  setMode("idle");
}

function deleteSelectedNode() {
  if (!selectedNodeId) return;
  nodes.delete(selectedNodeId);
  edges = edges.filter((edge) => edge.from !== selectedNodeId && edge.to !== selectedNodeId);
  if (pendingConnection?.from === selectedNodeId) pendingConnection = null;
  selectedNodeId = null;
  render();
}

function fitGraph() {
  const graphNodes = Array.from(nodes.values());
  if (graphNodes.length === 0) {
    camera = { centerX: 0, centerY: 0, zoom: 1 };
    render();
    return;
  }

  const minX = Math.min(...graphNodes.map((node) => node.x));
  const minY = Math.min(...graphNodes.map((node) => node.y));
  const maxX = Math.max(...graphNodes.map((node) => node.x + node.width));
  const maxY = Math.max(...graphNodes.map((node) => node.y + node.height));
  const graphW = maxX - minX + 240;
  const graphH = maxY - minY + 240;
  const fitScale = Math.min(screen.width / graphW, screen.height / graphH);
  const baseScale = Math.min(screen.width / FIT_REFERENCE.width, screen.height / FIT_REFERENCE.height);

  camera = {
    centerX: (minX + maxX) / 2,
    centerY: (minY + maxY) / 2,
    zoom: Math.max(0.25, Math.min(2.5, fitScale / baseScale)),
  };
  render();
}

function beginDrag(nodeId: string, e: PointerEvent) {
  const node = nodes.get(nodeId);
  if (!node) return;
  activeDrag = {
    nodeId,
    pointerId: e.pointerId,
    startPointer: pointerWorld(e),
    startNode: { x: node.x, y: node.y },
  };
  selectedNodeId = nodeId;
  (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  e.preventDefault();
  e.stopPropagation();
  render();
}

function handlePortPointerDown(nodeId: string, port: PortKind, e: PointerEvent) {
  e.preventDefault();
  e.stopPropagation();
  selectedNodeId = nodeId;

  if (port === "output") {
    setMode("connecting");
    pendingConnection = { from: nodeId, toPointer: pointerWorld(e) };
  } else if (pendingConnection && pendingConnection.from !== nodeId) {
    edges = edges.filter((edge) => !(edge.from === pendingConnection?.from && edge.to === nodeId));
    edges.push({ id: `edge-${pendingConnection.from}-${nodeId}`, from: pendingConnection.from, to: nodeId });
    pendingConnection = null;
    setMode("idle");
  }
  render();
}

function createNodeElement(node: GraphNode) {
  const el = document.createElement("article");
  el.className = "node";
  el.dataset.nodeId = node.id;
  el.innerHTML = `
    <button class="port" data-port="input" title="Input"></button>
    <button class="port" data-port="output" title="Output"></button>
    <div class="node-header">
      <span class="node-title"></span>
      <span class="node-kind"></span>
    </div>
    <div class="node-body">
      <div class="node-row"><span>Value</span><strong data-role="value"></strong></div>
      <div class="node-row"><span>Status</span><span>Ready</span></div>
    </div>`;

  el.addEventListener("pointerdown", (e) => {
    selectedNodeId = node.id;
    render();
    e.stopPropagation();
  });

  el.querySelector(".node-header")!.addEventListener("pointerdown", (e) => {
    beginDrag(node.id, e as PointerEvent);
  });

  for (const portEl of el.querySelectorAll<HTMLElement>(".port")) {
    portEl.addEventListener("pointerdown", (e) => {
      handlePortPointerDown(node.id, portEl.dataset.port as PortKind, e as PointerEvent);
    });
  }

  overlay.content.appendChild(el);
  nodeElements.set(node.id, el);
  return el;
}

function renderNodes() {
  for (const [id, el] of nodeElements) {
    if (!nodes.has(id)) {
      el.remove();
      nodeElements.delete(id);
    }
  }

  for (const node of nodes.values()) {
    const el = nodeElements.get(node.id) ?? createNodeElement(node);
    el.style.left = `${node.x}px`;
    el.style.top = `${node.y}px`;
    el.style.width = `${node.width}px`;
    el.style.minHeight = `${node.height}px`;
    el.classList.toggle("selected", node.id === selectedNodeId);
    el.querySelector(".node-title")!.textContent = node.title;
    el.querySelector(".node-kind")!.textContent = node.kind;
    el.querySelector("[data-role=value]")!.textContent = `${Math.round(node.x)}, ${Math.round(node.y)}`;
    for (const portEl of el.querySelectorAll<HTMLElement>(".port")) {
      portEl.classList.toggle(
        "active",
        pendingConnection?.from === node.id && portEl.dataset.port === "output",
      );
    }
  }
}

function renderEdges() {
  while (svg.firstChild) svg.firstChild.remove();

  for (const edge of edges) {
    const from = nodes.get(edge.from);
    const to = nodes.get(edge.to);
    if (!from || !to) continue;
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.classList.add("edge-path");
    path.setAttribute("d", edgePath(portPosition(from, "output"), portPosition(to, "input")));
    svg.appendChild(path);
  }

  if (pendingConnection) {
    const from = nodes.get(pendingConnection.from);
    if (from) {
      const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
      path.classList.add("edge-path", "preview");
      path.setAttribute("d", edgePath(portPosition(from, "output"), pendingConnection.toPointer));
      svg.appendChild(path);
    }
  }
}

function renderStatus() {
  statusEl.textContent =
    `${nodes.size} nodes · ${edges.length} edges · ` +
    `zoom ${camera.zoom.toFixed(2)} · ` +
    (mode === "placing"
      ? "click canvas to place"
      : mode === "connecting"
        ? pendingConnection
          ? "choose an input port"
          : "choose an output port"
        : "drag nodes or ports");
}

function render() {
  const t = transform();
  gridCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
  gridCtx.clearRect(0, 0, screen.width, screen.height);
  drawWorldGrid(gridCtx, t, screen, {
    levels: [
      {
        size: 40,
        color: cssVar("--grid-minor"),
        lineWidth: 1,
        minScreenSpacing: 8,
      },
      {
        size: 200,
        color: cssVar("--grid-major"),
        lineWidth: 1,
        minScreenSpacing: 24,
      },
    ],
  });
  overlay.sync(t);
  renderEdges();
  renderNodes();
  renderStatus();
}

const viewportControls = createViewportControls({
  target: window,
  getCamera: () => camera,
  setCamera: (nextCamera) => {
    camera = nextCamera;
    render();
  },
  getScreen: () => screen,
  getFit: () => FIT_REFERENCE,
});

viewport.addEventListener("pointerdown", (e) => {
  if (mode === "placing") {
    addNodeAt(pointerWorld(e));
  } else {
    selectedNodeId = null;
    if (mode === "connecting") pendingConnection = null;
    setMode("idle");
  }
});

window.addEventListener("pointermove", (e) => {
  if (activeDrag) {
    const node = nodes.get(activeDrag.nodeId);
    if (!node) return;
    const world = pointerWorld(e);
    node.x = activeDrag.startNode.x + world.x - activeDrag.startPointer.x;
    node.y = activeDrag.startNode.y + world.y - activeDrag.startPointer.y;
    render();
    return;
  }

  if (pendingConnection) {
    pendingConnection.toPointer = pointerWorld(e);
    render();
  }
});

window.addEventListener("pointerup", (e) => {
  if (activeDrag?.pointerId === e.pointerId) activeDrag = null;
});

window.addEventListener("pointercancel", (e) => {
  if (activeDrag?.pointerId === e.pointerId) activeDrag = null;
});

function resize() {
  screen = { width: window.innerWidth, height: window.innerHeight };
  dpr = window.devicePixelRatio || 1;
  gridCanvas.width = Math.round(screen.width * dpr);
  gridCanvas.height = Math.round(screen.height * dpr);
  gridCanvas.style.width = `${screen.width}px`;
  gridCanvas.style.height = `${screen.height}px`;
  render();
}

window.addEventListener("resize", resize);
colorSchemeQuery.addEventListener("change", render);

document.addEventListener("keydown", (e) => {
  if (e.key === "Delete" || e.key === "Backspace") {
    deleteSelectedNode();
  } else if (e.key === "Escape") {
    setMode("idle");
  }
});

addBtn.addEventListener("click", () => {
  setMode(mode === "placing" ? "idle" : "placing");
});

connectBtn.addEventListener("click", () => {
  setMode(mode === "connecting" ? "idle" : "connecting");
});

fitBtn.addEventListener("click", fitGraph);
deleteBtn.addEventListener("click", deleteSelectedNode);

if (import.meta.hot) {
  import.meta.hot.dispose(() => {
    viewportControls.dispose();
    overlay.destroy();
  });
}

resize();
fitGraph();
