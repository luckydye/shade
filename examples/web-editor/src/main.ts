import init, {
  ShadeDocument,
  ShadeRenderer,
  neutralColor,
  neutralTone,
  type LayerId,
} from "libshade";

const canvas = document.getElementById("canvas") as HTMLCanvasElement;
const ctx = canvas.getContext("2d")!;
const fileInput = document.getElementById("file") as HTMLInputElement;
const exposureEl = document.getElementById("exposure") as HTMLInputElement;
const contrastEl = document.getElementById("contrast") as HTMLInputElement;
const saturationEl = document.getElementById("saturation") as HTMLInputElement;
const vignetteEl = document.getElementById("vignette") as HTMLInputElement;

await init();
const renderer = await ShadeRenderer.create();

let doc: ShadeDocument | null = null;
let gradeLayer: LayerId | null = null;

async function render() {
  if (!doc) return;
  const frame = await renderer.render(doc);
  canvas.width = frame.width;
  canvas.height = frame.height;
  ctx.putImageData(
    new ImageData(new Uint8ClampedArray(frame.pixels), frame.width, frame.height),
    0,
    0,
  );
}

function applySliders(recordHistory: boolean) {
  if (!doc || gradeLayer === null) return;
  doc.apply({
    SetAdjustment: {
      layer: gradeLayer,
      op: {
        Tone: {
          ...neutralTone(),
          exposure: Number(exposureEl.value),
          contrast: Number(contrastEl.value),
        },
      },
    },
  });
  doc.apply({
    SetAdjustment: {
      layer: gradeLayer,
      op: {
        Color: {
          ...neutralColor(),
          saturation: Number(saturationEl.value),
        },
      },
    },
  });
  doc.apply({
    SetAdjustment: {
      layer: gradeLayer,
      op: {
        Vignette: {
          amount: Number(vignetteEl.value),
          midpoint: 0.5,
          feather: 0.25,
          roundness: 1.0,
        },
      },
    },
  });
  if (recordHistory) doc.record();
  void render();
}

fileInput.addEventListener("change", async () => {
  const file = fileInput.files?.[0];
  if (!file) return;
  const bytes = new Uint8Array(await file.arrayBuffer());
  doc?.free();
  doc = ShadeDocument.fromImageBytes(bytes, file.name);
  gradeLayer =
    doc.apply({
      AddAdjustmentLayer: { ops: [{ Tone: neutralTone() }] },
    }) ?? null;
  doc.recordStep();
  await render();
});

for (const el of [exposureEl, contrastEl, saturationEl, vignetteEl]) {
  el.addEventListener("input", () => applySliders(false));
  el.addEventListener("change", () => applySliders(true));
}

document.getElementById("undo")!.addEventListener("click", () => {
  if (doc?.undo()) void render();
});

document.getElementById("redo")!.addEventListener("click", () => {
  if (doc?.redo()) void render();
});

document.getElementById("export")!.addEventListener("click", async () => {
  if (!doc) return;
  await navigator.clipboard.writeText(doc.exportPresetJson());
});
