export interface SampledColor {
  red: number;
  green: number;
  blue: number;
  alpha: number;
  colorSpace: PredefinedColorSpace;
}

type ColorMatrix3x3 = readonly [
  readonly [number, number, number],
  readonly [number, number, number],
  readonly [number, number, number],
];

const LINEAR_SRGB_TO_AP1 = [
  [0.6130974, 0.3395229, 0.0473796],
  [0.0701442, 0.9163569, 0.0134989],
  [0.0205687, 0.1095698, 0.8698615],
] as const satisfies ColorMatrix3x3;

const DISPLAY_P3_TO_LINEAR_SRGB = [
  [1.2249, -0.2247, 0.0],
  [-0.042, 1.0419, 0.0],
  [-0.0197, -0.0786, 1.0983],
] as const satisfies ColorMatrix3x3;

function clamp(value: number, min: number, max: number) {
  return Math.min(Math.max(value, min), max);
}

function srgbToLinearChannel(value: number) {
  if (value <= 0.04045) {
    return value / 12.92;
  }
  return ((value + 0.055) / 1.055) ** 2.4;
}

function applyColorMatrix(
  matrix: ColorMatrix3x3,
  red: number,
  green: number,
  blue: number,
) {
  return {
    red: matrix[0][0] * red + matrix[0][1] * green + matrix[0][2] * blue,
    green: matrix[1][0] * red + matrix[1][1] * green + matrix[1][2] * blue,
    blue: matrix[2][0] * red + matrix[2][1] * green + matrix[2][2] * blue,
  };
}

function sampleToLinearAp1(color: SampledColor) {
  const linearDisplay = {
    red: srgbToLinearChannel(color.red),
    green: srgbToLinearChannel(color.green),
    blue: srgbToLinearChannel(color.blue),
  };
  const linearSrgb =
    color.colorSpace === "display-p3"
      ? applyColorMatrix(
          DISPLAY_P3_TO_LINEAR_SRGB,
          linearDisplay.red,
          linearDisplay.green,
          linearDisplay.blue,
        )
      : linearDisplay;
  return applyColorMatrix(
    LINEAR_SRGB_TO_AP1,
    linearSrgb.red,
    linearSrgb.green,
    linearSrgb.blue,
  );
}

export function whiteBalanceCorrectionFromColor(color: SampledColor) {
  const linearAp1 = sampleToLinearAp1(color);
  const floor = 1 / 65536;
  const logRed = Math.log2(Math.max(floor, linearAp1.red));
  const logGreen = Math.log2(Math.max(floor, linearAp1.green));
  const logBlue = Math.log2(Math.max(floor, linearAp1.blue));
  const temperature = clamp(logBlue - logRed, -1, 1);
  const balancedRed = logRed + temperature * 0.5;
  const balancedBlue = logBlue - temperature * 0.5;
  const magentaGreenBase = (balancedRed + balancedBlue) * 0.5;
  const tint = clamp((logGreen - magentaGreenBase) / 0.375, -1, 1);
  return { temperature, tint };
}
