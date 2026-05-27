import { createEffect, onCleanup } from "solid-js";

export interface PinchGestureOptions {
  target: () => HTMLElement | null;
  stepScale?: number;
  wheelStepDelta?: number;
  onDelta: (delta: number) => void;
}

function touchDistance(touches: TouchList) {
  if (touches.length < 2) return null;
  const first = touches[0];
  const second = touches[1];
  return Math.hypot(first.clientX - second.clientX, first.clientY - second.clientY);
}

export function usePinchGesture(options: PinchGestureOptions) {
  const {
    target,
    stepScale = 1.045,
    wheelStepDelta = 18,
    onDelta,
  } = options;
  let touchStartDistance: number | null = null;
  let touchAppliedDelta = 0;
  let wheelDelta = 0;
  let gestureSessionStartScale: number | null = null;
  let gestureSessionBaseDelta = 0;
  let gestureAppliedDelta = 0;
  let gestureStartedInsideTarget = false;
  let gestureEndTimeout: ReturnType<typeof setTimeout> | null = null;

  const scaleToDelta = (scale: number) =>
    Math.trunc(Math.log(scale) / Math.log(stepScale));

  const emitDelta = (
    source: "touch" | "wheel" | "gesture",
    delta: number,
    detail: Record<string, unknown>,
  ) => {
    if (delta === 0) return;
    console.log(`[pinch-${source}-delta]`, { delta, ...detail });
    onDelta(delta);
  };

  const onTouchStart = (event: TouchEvent) => {
    const distance = touchDistance(event.touches);
    if (distance === null) return;
    touchStartDistance = distance;
    touchAppliedDelta = 0;
    event.stopPropagation();
  };

  const onTouchMove = (event: TouchEvent) => {
    if (touchStartDistance === null) return;
    const distance = touchDistance(event.touches);
    if (distance === null) {
      touchStartDistance = null;
      touchAppliedDelta = 0;
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    const nextDelta = scaleToDelta(distance / touchStartDistance);
    const delta = nextDelta - touchAppliedDelta;
    if (delta !== 0) {
      emitDelta("touch", delta, {
        startDistance: touchStartDistance,
        distance,
        scale: distance / touchStartDistance,
        nextDelta,
        appliedDelta: touchAppliedDelta,
      });
      touchAppliedDelta = nextDelta;
    }
  };

  const onTouchEnd = (event: TouchEvent) => {
    if (event.touches.length >= 2) {
      touchStartDistance = touchDistance(event.touches);
      touchAppliedDelta = 0;
      return;
    }
    touchStartDistance = null;
    touchAppliedDelta = 0;
  };

  const onWheel = (event: WheelEvent) => {
    if (!event.ctrlKey) return;
    console.log("[pinch-wheel-event]", {
      isBrowserPinchWheel: event.ctrlKey,
      rawDeltaY: event.deltaY,
      deltaMode: event.deltaMode,
    });
    event.preventDefault();
    event.stopPropagation();
    const deltaModeScale =
      event.deltaMode === WheelEvent.DOM_DELTA_LINE
        ? 16
        : event.deltaMode === WheelEvent.DOM_DELTA_PAGE
          ? window.innerHeight
          : 1;
    const delta = event.deltaY * deltaModeScale;
    wheelDelta += delta;
    if (wheelDelta <= -wheelStepDelta) {
      const steps = Math.floor(Math.abs(wheelDelta) / wheelStepDelta);
      emitDelta("wheel", steps, {
        rawDeltaY: event.deltaY,
        deltaMode: event.deltaMode,
        delta,
        wheelDelta,
        wheelStepDelta,
      });
      wheelDelta += steps * wheelStepDelta;
    } else if (wheelDelta >= wheelStepDelta) {
      const steps = Math.floor(wheelDelta / wheelStepDelta);
      emitDelta("wheel", -steps, {
        rawDeltaY: event.deltaY,
        deltaMode: event.deltaMode,
        delta,
        wheelDelta,
        wheelStepDelta,
      });
      wheelDelta -= steps * wheelStepDelta;
    } else {
      console.log("[pinch-wheel-pending]", {
        rawDeltaY: event.deltaY,
        deltaMode: event.deltaMode,
        delta,
        wheelDelta,
        wheelStepDelta,
        direction: "pending",
        steps: 0,
      });
    }
  };

  const gestureScale = (event: Event) => {
    const candidate = event as Event & { scale?: unknown };
    return typeof candidate.scale === "number" && Number.isFinite(candidate.scale)
      ? candidate.scale
      : null;
  };

  const onGestureStart = (event: Event) => {
    const scale = gestureScale(event);
    if (scale === null) return;
    event.preventDefault();
    event.stopPropagation();
    if (gestureEndTimeout) {
      clearTimeout(gestureEndTimeout);
      gestureEndTimeout = null;
    }
    console.log("[pinch-gesture-start]", {
      scale,
      continuing: gestureSessionStartScale !== null || gestureAppliedDelta !== 0,
      baseDelta: gestureAppliedDelta,
    });
    gestureSessionStartScale = scale;
    gestureSessionBaseDelta = gestureAppliedDelta;
  };

  const onGestureChange = (event: Event) => {
    const scale = gestureScale(event);
    if (scale === null) return;
    event.preventDefault();
    event.stopPropagation();
    if (gestureSessionStartScale === null) {
      gestureSessionStartScale = scale;
      gestureSessionBaseDelta = gestureAppliedDelta;
      return;
    }
    const sessionScale = scale / gestureSessionStartScale;
    const sessionDelta = scaleToDelta(sessionScale);
    const targetDelta = gestureSessionBaseDelta + sessionDelta;
    const delta = targetDelta - gestureAppliedDelta;
    if (delta !== 0) {
      emitDelta("gesture", delta, {
        scale,
        sessionStartScale: gestureSessionStartScale,
        sessionScale,
        sessionDelta,
        baseDelta: gestureSessionBaseDelta,
        previousAppliedDelta: gestureAppliedDelta,
        targetDelta,
      });
    } else {
      console.log("[pinch-gesture-progress]", {
        scale,
        sessionStartScale: gestureSessionStartScale,
        sessionScale,
        sessionDelta,
        baseDelta: gestureSessionBaseDelta,
        appliedDelta: gestureAppliedDelta,
      });
    }
    gestureAppliedDelta = targetDelta;
  };

  const resetGesture = () => {
    gestureSessionStartScale = null;
    gestureSessionBaseDelta = 0;
    gestureAppliedDelta = 0;
    gestureStartedInsideTarget = false;
    gestureEndTimeout = null;
  };

  const onGestureEnd = (event: Event) => {
    console.log("[pinch-gesture-end]");
    event.preventDefault();
    event.stopPropagation();
    if (gestureEndTimeout) {
      clearTimeout(gestureEndTimeout);
    }
    gestureEndTimeout = setTimeout(resetGesture, 350);
  };

  createEffect(() => {
    const element = target();
    if (!(element instanceof HTMLElement)) {
      return;
    }

    const isInsideTarget = (event: Event) =>
      event.target instanceof Node && element.contains(event.target);
    const handleWheel = (event: WheelEvent) => {
      if (isInsideTarget(event)) {
        onWheel(event);
      }
    };
    const handleGestureStart = (event: Event) => {
      const insideTarget = isInsideTarget(event);
      if (insideTarget || gestureStartedInsideTarget || gestureEndTimeout) {
        gestureStartedInsideTarget = true;
        onGestureStart(event);
      }
    };
    const handleGestureChange = (event: Event) => {
      if (gestureStartedInsideTarget) {
        onGestureChange(event);
      }
    };
    const handleGestureEnd = (event: Event) => {
      if (gestureStartedInsideTarget) {
        onGestureEnd(event);
      }
    };

    const touchOptions: AddEventListenerOptions = { passive: false };
    const captureOptions: AddEventListenerOptions = { passive: false, capture: true };
    element.addEventListener("touchstart", onTouchStart, touchOptions);
    element.addEventListener("touchmove", onTouchMove, touchOptions);
    element.addEventListener("touchend", onTouchEnd, touchOptions);
    element.addEventListener("touchcancel", onTouchEnd, touchOptions);
    window.addEventListener("wheel", handleWheel, captureOptions);
    window.addEventListener("gesturestart", handleGestureStart, captureOptions);
    window.addEventListener("gesturechange", handleGestureChange, captureOptions);
    window.addEventListener("gestureend", handleGestureEnd, captureOptions);

    onCleanup(() => {
      element.removeEventListener("touchstart", onTouchStart, touchOptions);
      element.removeEventListener("touchmove", onTouchMove, touchOptions);
      element.removeEventListener("touchend", onTouchEnd, touchOptions);
      element.removeEventListener("touchcancel", onTouchEnd, touchOptions);
      window.removeEventListener("wheel", handleWheel, captureOptions);
      window.removeEventListener("gesturestart", handleGestureStart, captureOptions);
      window.removeEventListener("gesturechange", handleGestureChange, captureOptions);
      window.removeEventListener("gestureend", handleGestureEnd, captureOptions);
      if (gestureEndTimeout) {
        clearTimeout(gestureEndTimeout);
      }
      touchStartDistance = null;
      touchAppliedDelta = 0;
      wheelDelta = 0;
      resetGesture();
    });
  });
}
