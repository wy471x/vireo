import { useCallback, useEffect, useRef, useState } from 'react';
import {
  AlertTriangle,
  Loader2,
  Power,
  RefreshCw,
  RotateCw,
  ShieldAlert,
} from 'lucide-react';
import type {
  EncodedVideoPacket,
  HudSnap,
  LinkPath,
  LinkTelemetry,
  ModifierMapping,
  RemoteInputEvent,
  ScaleMode,
  SessionInfo,
  TransportKind,
} from '../types';
import { WebCodecsRenderer, checkWebCodecsSupport } from '../video/WebCodecsRenderer';
import { FloatingHud } from './FloatingHud';

interface ControlCanvasProps {
  session: SessionInfo;
  telemetry: LinkTelemetry | null;
  modifierMapping: ModifierMapping;
  transportKind: TransportKind;
  disconnectedReason: string | null;
  onSendInput: (event: RemoteInputEvent) => void;
  onSendClipboard: (text: string) => void;
  onRequestKeyframe: () => void;
  onReconnect: () => void;
  onDisconnect: () => void;
  registerFrameSink: (sink: ((packet: EncodedVideoPacket) => void) | null) => void;
  toastMessage: string | null;
  onToast: (message: string) => void;
}

const STALL_THRESHOLD_MS = 1500;
const DOUBLE_TAP_CTRL_MS = 350;

function mapDomMouseButton(button: number): number {
  switch (button) {
    case 0:
      return 1; // left
    case 1:
      return 2; // middle
    case 2:
      return 3; // right
    case 3:
      return 4; // back/side
    case 4:
      return 5; // forward/extra
    default:
      return 1;
  }
}

export function ControlCanvas({
  session,
  telemetry,
  modifierMapping,
  transportKind,
  disconnectedReason,
  onSendInput,
  onSendClipboard,
  onRequestKeyframe,
  onReconnect,
  onDisconnect,
  registerFrameSink,
  toastMessage,
  onToast,
}: ControlCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const rendererRef = useRef<WebCodecsRenderer | null>(null);
  const pressedKeysRef = useRef<Set<string>>(new Set());
  const lastRightCtrlAtRef = useRef<number>(0);
  const lastFrameAtRef = useRef<number>(0);
  const sessionStartAtRef = useRef<number>(performance.now());
  const hideHudTimerRef = useRef<number | null>(null);
  const prevPathRef = useRef<LinkPath>(session.path);

  const [hudVisible, setHudVisible] = useState(true);
  const [hudPinned, setHudPinned] = useState(false);
  const [hudSnap, setHudSnap] = useState<HudSnap>('center');
  const [scaleMode, setScaleMode] = useState<ScaleMode>('fit');
  const [pointerLocked, setPointerLocked] = useState(false);
  const [inputGrabbed, setInputGrabbed] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [hasFirstFrame, setHasFirstFrame] = useState(false);
  const [stalledSeconds, setStalledSeconds] = useState<number | null>(null);
  const [decoderWarning, setDecoderWarning] = useState<string | null>(null);

  const webCodecs = checkWebCodecsSupport();
  const swapCmdCtrl = modifierMapping === 'swap_cmd_ctrl';

  // Auto-hide HUD 3s after connect or hover exit.
  const scheduleHudHide = useCallback(
    (delayMs = 2000) => {
      if (hideHudTimerRef.current !== null) {
        window.clearTimeout(hideHudTimerRef.current);
      }
      if (hudPinned) return;
      hideHudTimerRef.current = window.setTimeout(() => {
        setHudVisible(false);
      }, delayMs);
    },
    [hudPinned]
  );

  useEffect(() => {
    scheduleHudHide(3000);
    return () => {
      if (hideHudTimerRef.current !== null) {
        window.clearTimeout(hideHudTimerRef.current);
      }
    };
  }, [scheduleHudHide]);

  // Notify on live path hot-switch (Relay <-> P2P / LAN).
  useEffect(() => {
    const nextPath = telemetry?.path ?? session.path;
    if (nextPath !== prevPathRef.current) {
      if (nextPath === 'p2p_direct') {
        onToast(`Hot-switched to P2P Direct · ${telemetry?.rttMs ?? session.rttMs}ms`);
      } else if (nextPath === 'lan_direct') {
        onToast(`Hot-switched to LAN Direct · ${telemetry?.rttMs ?? session.rttMs}ms`);
      } else if (nextPath === 'relay') {
        onToast('Switched to Relay fallback (≤4.9 Mbps cap)');
      }
      prevPathRef.current = nextPath;
    }
  }, [telemetry?.path, telemetry?.rttMs, session.path, session.rttMs, onToast]);

  // Initialize WebCodecs decoder renderer and bind frame sink.
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;

    sessionStartAtRef.current = performance.now();
    lastFrameAtRef.current = 0;
    setHasFirstFrame(false);
    setStalledSeconds(null);
    setDecoderWarning(null);

    const renderer = new WebCodecsRenderer(canvas, {
      onFirstFrame: () => {
        setHasFirstFrame(true);
        setStalledSeconds(null);
        setDecoderWarning(null);
      },
      onFrameRendered: (ts) => {
        lastFrameAtRef.current = ts;
        setStalledSeconds(null);
      },
      onError: (msg) => {
        setDecoderWarning(msg);
      },
      onRequestKeyframe: () => {
        onRequestKeyframe();
      },
    });

    rendererRef.current = renderer;
    registerFrameSink((packet) => {
      renderer.decode(packet);
    });

    return () => {
      registerFrameSink(null);
      renderer.destroy();
      rendererRef.current = null;
    };
  }, [onRequestKeyframe, registerFrameSink]);

  // 1.5s frame-stall detector — never silently freeze!
  useEffect(() => {
    const timer = window.setInterval(() => {
      if (disconnectedReason || !webCodecs.supported) {
        setStalledSeconds(null);
        return;
      }
      const now = performance.now();
      const refTime =
        lastFrameAtRef.current > 0 ? lastFrameAtRef.current : sessionStartAtRef.current;
      const elapsed = now - refTime;
      if (elapsed >= STALL_THRESHOLD_MS) {
        setStalledSeconds(elapsed / 1000);
      } else {
        setStalledSeconds(null);
      }
    }, 250);
    return () => window.clearInterval(timer);
  }, [disconnectedReason, webCodecs.supported]);

  const releaseAllHeldKeys = useCallback(() => {
    for (const code of pressedKeysRef.current) {
      onSendInput({
        type: 'key',
        code,
        pressed: false,
        swap_cmd_ctrl: swapCmdCtrl,
      });
    }
    pressedKeysRef.current.clear();
  }, [onSendInput, swapCmdCtrl]);

  const releaseInputGrab = useCallback(
    (showNotice = true) => {
      if (document.pointerLockElement) {
        document.exitPointerLock();
      }
      setPointerLocked(false);
      setInputGrabbed(false);
      releaseAllHeldKeys();
      if (showNotice) {
        onToast('Input released — double-tap Right Ctrl anytime to toggle');
      }
    },
    [onToast, releaseAllHeldKeys]
  );

  const toggleInputGrab = useCallback(() => {
    if (pointerLocked || inputGrabbed) {
      releaseInputGrab(true);
      return;
    }
    setInputGrabbed(true);
    const canvas = canvasRef.current;
    if (canvas && canvas.requestPointerLock) {
      try {
        const res = canvas.requestPointerLock() as unknown as Promise<void> | undefined;
        if (res && typeof res.catch === 'function') {
          res.catch(() => {
            // Pointer lock may require gesture; keep keyboard grab active
          });
        }
      } catch {
        // Fallback to keyboard grab without pointer lock
      }
    }
    onToast('Input grabbed — double-tap Right Ctrl to release');
  }, [inputGrabbed, onToast, pointerLocked, releaseInputGrab]);

  const toggleFullscreen = useCallback(() => {
    const el = containerRef.current;
    if (!el) return;
    if (!document.fullscreenElement) {
      el.requestFullscreen?.().catch(() => {});
    } else {
      document.exitFullscreen?.().catch(() => {});
    }
  }, []);

  const handleSyncClipboard = useCallback(async () => {
    try {
      if (!navigator.clipboard?.readText) {
        onToast('Clipboard API unavailable in this browser context');
        return;
      }
      const text = await navigator.clipboard.readText();
      if (!text) {
        onToast('Local clipboard is empty');
        return;
      }
      onSendClipboard(text);
      onToast(`Synced clipboard to ${session.peerName} (${text.length} chars)`);
    } catch {
      onToast('Clipboard read denied by browser permission');
    }
  }, [onSendClipboard, onToast, session.peerName]);

  // Pointer lock & fullscreen listeners.
  useEffect(() => {
    const onPointerLockChange = () => {
      const locked = document.pointerLockElement === canvasRef.current;
      setPointerLocked(locked);
      if (!locked) {
        setInputGrabbed(false);
      }
    };
    const onFullscreenChange = () => {
      setIsFullscreen(Boolean(document.fullscreenElement));
    };
    document.addEventListener('pointerlockchange', onPointerLockChange);
    document.addEventListener('fullscreenchange', onFullscreenChange);
    return () => {
      document.removeEventListener('pointerlockchange', onPointerLockChange);
      document.removeEventListener('fullscreenchange', onFullscreenChange);
    };
  }, []);

  // Keyboard capture + Double-tap Right Ctrl emergency release + reserved shortcuts.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (disconnectedReason) return;

      // Reserved local control shortcuts: Ctrl + Alt + Shift + M / F / Q
      if (e.ctrlKey && e.altKey && e.shiftKey) {
        if (e.code === 'KeyM') {
          e.preventDefault();
          setHudVisible((v) => !v);
          return;
        }
        if (e.code === 'KeyF') {
          e.preventDefault();
          toggleFullscreen();
          return;
        }
        if (e.code === 'KeyQ') {
          e.preventDefault();
          onDisconnect();
          return;
        }
      }

      // Double-tap Right Ctrl emergency release
      if (e.code === 'ControlRight' && !e.repeat) {
        const now = performance.now();
        if (now - lastRightCtrlAtRef.current <= DOUBLE_TAP_CTRL_MS) {
          e.preventDefault();
          lastRightCtrlAtRef.current = 0;
          if (pointerLocked || inputGrabbed) {
            releaseInputGrab(true);
          } else {
            toggleInputGrab();
          }
          return;
        }
        lastRightCtrlAtRef.current = now;
      }

      if (!e.code) return;
      e.preventDefault();
      pressedKeysRef.current.add(e.code);
      onSendInput({
        type: 'key',
        code: e.code,
        pressed: true,
        swap_cmd_ctrl: swapCmdCtrl,
      });
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (disconnectedReason || !e.code) return;
      e.preventDefault();
      pressedKeysRef.current.delete(e.code);
      onSendInput({
        type: 'key',
        code: e.code,
        pressed: false,
        swap_cmd_ctrl: swapCmdCtrl,
      });
    };

    const onWindowBlur = () => {
      releaseAllHeldKeys();
    };

    window.addEventListener('keydown', onKeyDown, { capture: true });
    window.addEventListener('keyup', onKeyUp, { capture: true });
    window.addEventListener('blur', onWindowBlur);
    return () => {
      window.removeEventListener('keydown', onKeyDown, { capture: true });
      window.removeEventListener('keyup', onKeyUp, { capture: true });
      window.removeEventListener('blur', onWindowBlur);
    };
  }, [
    disconnectedReason,
    inputGrabbed,
    onDisconnect,
    onSendInput,
    pointerLocked,
    releaseAllHeldKeys,
    releaseInputGrab,
    swapCmdCtrl,
    toggleFullscreen,
    toggleInputGrab,
  ]);

  // Compute normalized 0..1 coordinates within the rendered <canvas> rect.
  const sendNormalizedPointer = (clientX: number, clientY: number) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const x = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
    const y = Math.min(1, Math.max(0, (clientY - rect.top) / rect.height));
    onSendInput({ type: 'mouse_move_abs', x, y });
  };

  const handleMouseMove = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (disconnectedReason) return;
    if (document.pointerLockElement === canvasRef.current) {
      if (e.movementX !== 0 || e.movementY !== 0) {
        onSendInput({
          type: 'mouse_move_rel',
          dx: Math.round(e.movementX),
          dy: Math.round(e.movementY),
        });
      }
    } else {
      sendNormalizedPointer(e.clientX, e.clientY);
    }
  };

  const handleMouseDown = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (disconnectedReason) return;
    e.preventDefault();
    if (document.pointerLockElement !== canvasRef.current) {
      sendNormalizedPointer(e.clientX, e.clientY);
    }
    onSendInput({
      type: 'mouse_button',
      button: mapDomMouseButton(e.button),
      pressed: true,
    });
  };

  const handleMouseUp = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (disconnectedReason) return;
    e.preventDefault();
    onSendInput({
      type: 'mouse_button',
      button: mapDomMouseButton(e.button),
      pressed: false,
    });
  };

  const handleWheel = (e: React.WheelEvent<HTMLCanvasElement>) => {
    if (disconnectedReason) return;
    e.preventDefault();
    // Linux evdev REL_WHEEL uses positive = scroll up, negative = scroll down.
    const dy = e.deltaY === 0 ? 0 : e.deltaY < 0 ? 1 : -1;
    const dx = e.deltaX === 0 ? 0 : e.deltaX > 0 ? 1 : -1;
    if (dx !== 0 || dy !== 0) {
      onSendInput({ type: 'mouse_wheel', dx, dy });
    }
  };

  const showStallOverlay = !disconnectedReason && stalledSeconds !== null && webCodecs.supported;

  return (
    <div
      ref={containerRef}
      className="relative flex h-full w-full flex-col overflow-hidden bg-[#090B0E] select-none"
    >
      {/* Floating Auto-Hiding Top HUD Pill */}
      <FloatingHud
        visible={hudVisible}
        pinned={hudPinned}
        snap={hudSnap}
        session={session}
        telemetry={telemetry}
        disconnected={Boolean(disconnectedReason)}
        scaleMode={scaleMode}
        pointerLocked={pointerLocked}
        inputGrabbed={inputGrabbed}
        isFullscreen={isFullscreen}
        transportKind={transportKind}
        onMouseEnter={() => {
          if (hideHudTimerRef.current !== null) {
            window.clearTimeout(hideHudTimerRef.current);
          }
          setHudVisible(true);
        }}
        onMouseLeave={() => scheduleHudHide(1500)}
        onTogglePin={() => {
          setHudPinned((prev) => {
            const next = !prev;
            if (next) setHudVisible(true);
            return next;
          });
        }}
        onSnapChange={setHudSnap}
        onToggleScale={() => setScaleMode((m) => (m === 'fit' ? 'native' : 'fit'))}
        onToggleInputGrab={toggleInputGrab}
        onSyncClipboard={handleSyncClipboard}
        onRequestKeyframe={() => {
          onRequestKeyframe();
          onToast('Requested fresh keyframe');
        }}
        onToggleFullscreen={toggleFullscreen}
        onDisconnect={onDisconnect}
      />

      {/* WebCodecs Capability Fallback Banner */}
      {!webCodecs.supported && (
        <div className="z-30 mx-auto mt-16 max-w-xl rounded-xl border border-[#F59E0B]/40 bg-[#14171D]/95 p-5 shadow-2xl">
          <div className="flex items-start gap-3">
            <ShieldAlert className="mt-0.5 h-5 w-5 shrink-0 text-[#F59E0B]" />
            <div>
              <h2 className="text-sm font-semibold text-[#FEF3C7]">
                WebCodecs VideoDecoder Unsupported
              </h2>
              <p className="mt-1 text-xs leading-relaxed text-[#CBD5E1]">
                {webCodecs.reason}
              </p>
              <p className="mt-2 text-[11px] text-[#94A3B8]">
                The encrypted Vireo session to <strong className="text-[#F1F5F9]">{session.peerName}</strong>{' '}
                is active, but video frames cannot be rendered without WebCodecs.
              </p>
              <div className="mt-3 flex items-center gap-2">
                <button
                  type="button"
                  onClick={onDisconnect}
                  className="rounded-lg bg-[#EF4444] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[#DC2626]"
                >
                  Disconnect
                </button>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Full-bleed Video Surface */}
      <div
        className={`flex flex-1 items-center justify-center bg-[#090B0E] ${
          scaleMode === 'native' ? 'overflow-auto' : 'overflow-hidden'
        }`}
      >
        <canvas
          ref={canvasRef}
          onMouseMove={handleMouseMove}
          onMouseDown={handleMouseDown}
          onMouseUp={handleMouseUp}
          onWheel={handleWheel}
          onContextMenu={(e) => e.preventDefault()}
          className={`bg-[#090B0E] outline-none ${
            scaleMode === 'fit'
              ? 'max-h-full max-w-full object-contain'
              : 'shrink-0'
          } ${pointerLocked ? 'cursor-none' : 'cursor-crosshair'}`}
        />
      </div>

      {/* Waiting for first frame subtle indicator (<1.5s) */}
      {!hasFirstFrame && !showStallOverlay && !disconnectedReason && webCodecs.supported && (
        <div className="pointer-events-none fixed inset-0 z-20 flex items-center justify-center">
          <div className="hud-glass flex items-center gap-2.5 rounded-full px-4 py-2 text-xs text-[#CBD5E1]">
            <Loader2 className="h-3.5 w-3.5 animate-spin text-[#38BDF8]" />
            <span>Waiting for first keyframe from {session.peerName}…</span>
          </div>
        </div>
      )}

      {/* 1.5s Frame-Stall Recovery Overlay (never silently freeze) */}
      {showStallOverlay && (
        <div className="fixed inset-0 z-30 flex items-center justify-center bg-[#090B0E]/65 backdrop-blur-xs">
          <div className="w-full max-w-md rounded-2xl border border-[#F59E0B]/35 bg-[#14171D]/95 p-5 shadow-2xl">
            <div className="flex items-start gap-3">
              <AlertTriangle className="mt-0.5 h-5 w-5 shrink-0 text-[#F59E0B]" />
              <div className="flex-1">
                <div className="flex items-center justify-between">
                  <h3 className="text-sm font-semibold text-[#F1F5F9]">
                    {hasFirstFrame ? 'Video Stream Stalled' : 'No Video Frame Received Yet'}
                  </h3>
                  <span className="tabular-nums-mono rounded bg-[#F59E0B]/15 px-2 py-0.5 text-[11px] font-semibold text-[#F59E0B]">
                    {stalledSeconds.toFixed(1)}s
                  </span>
                </div>
                <p className="mt-1.5 text-xs leading-relaxed text-[#94A3B8]">
                  No decoded frame from <span className="text-[#F1F5F9]">{session.peerName}</span>{' '}
                  for over 1.5s. The host screen may be idle, locked, or experiencing packet loss.
                </p>
                {decoderWarning && (
                  <p className="tabular-nums-mono mt-2 rounded bg-black/40 px-2.5 py-1.5 text-[11px] text-[#FCA5A5]">
                    {decoderWarning}
                  </p>
                )}
                <div className="mt-4 flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      onRequestKeyframe();
                      onToast('Sent keyframe recovery request');
                    }}
                    className="inline-flex items-center gap-1.5 rounded-lg bg-[#38BDF8] px-3.5 py-2 text-xs font-semibold text-[#090B0E] transition hover:bg-[#7DD3FC]"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    <span>Request Keyframe</span>
                  </button>
                  <button
                    type="button"
                    onClick={onReconnect}
                    className="inline-flex items-center gap-1.5 rounded-lg border border-white/15 bg-[#1B2028] px-3.5 py-2 text-xs font-medium text-[#F1F5F9] transition hover:bg-[#202631]"
                  >
                    <RotateCw className="h-3.5 w-3.5" />
                    <span>Reconnect</span>
                  </button>
                  <button
                    type="button"
                    onClick={onDisconnect}
                    className="inline-flex items-center gap-1.5 rounded-lg bg-[#EF4444]/90 px-3.5 py-2 text-xs font-semibold text-white transition hover:bg-[#EF4444]"
                  >
                    <Power className="h-3.5 w-3.5" />
                    <span>Disconnect</span>
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Disconnected Recovery Overlay */}
      {disconnectedReason && (
        <div className="fixed inset-0 z-30 flex items-center justify-center bg-[#090B0E]/80 backdrop-blur-sm">
          <div className="w-full max-w-md rounded-2xl border border-[#EF4444]/35 bg-[#14171D] p-6 shadow-2xl">
            <div className="flex items-start gap-3">
              <Power className="mt-0.5 h-5 w-5 shrink-0 text-[#EF4444]" />
              <div className="flex-1">
                <h3 className="text-sm font-semibold text-[#F1F5F9]">
                  Session Disconnected
                </h3>
                <p className="mt-1.5 text-xs leading-relaxed text-[#94A3B8]">
                  {disconnectedReason}
                </p>
                <div className="mt-4 flex items-center gap-2.5">
                  <button
                    type="button"
                    onClick={onReconnect}
                    className="inline-flex items-center gap-1.5 rounded-lg bg-[#38BDF8] px-4 py-2 text-xs font-semibold text-[#090B0E] transition hover:bg-[#7DD3FC]"
                  >
                    <RotateCw className="h-3.5 w-3.5" />
                    <span>Reconnect</span>
                  </button>
                  <button
                    type="button"
                    onClick={onDisconnect}
                    className="rounded-lg border border-white/12 bg-[#1B2028] px-4 py-2 text-xs font-medium text-[#CBD5E1] transition hover:text-[#F1F5F9]"
                  >
                    Back to Home
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Bottom Ephemeral Toast */}
      {toastMessage && (
        <div className="pointer-events-none fixed inset-x-0 bottom-5 z-40 flex justify-center px-4">
          <div className="hud-glass rounded-full px-4 py-2 text-xs font-medium text-[#F1F5F9]">
            {toastMessage}
          </div>
        </div>
      )}
    </div>
  );
}
