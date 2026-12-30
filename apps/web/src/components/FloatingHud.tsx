import { useState } from 'react';
import {
  AlignCenter,
  AlignLeft,
  AlignRight,
  ClipboardCopy,
  Maximize2,
  Minimize2,
  MousePointerClick,
  Pin,
  PinOff,
  Power,
  RefreshCw,
  Scaling,
} from 'lucide-react';
import type {
  HudSnap,
  LinkTelemetry,
  ScaleMode,
  SessionInfo,
  TransportKind,
} from '../types';
import { formatBitrate } from '../utils/deviceCode';
import { LinkPathBadge, getLinkPathMeta } from './LinkPathBadge';

interface FloatingHudProps {
  visible: boolean;
  pinned: boolean;
  snap: HudSnap;
  session: SessionInfo;
  telemetry: LinkTelemetry | null;
  disconnected: boolean;
  scaleMode: ScaleMode;
  pointerLocked: boolean;
  inputGrabbed: boolean;
  isFullscreen: boolean;
  transportKind: TransportKind;
  onMouseEnter: () => void;
  onMouseLeave: () => void;
  onTogglePin: () => void;
  onSnapChange: (snap: HudSnap) => void;
  onToggleScale: () => void;
  onToggleInputGrab: () => void;
  onSyncClipboard: () => void;
  onRequestKeyframe: () => void;
  onToggleFullscreen: () => void;
  onDisconnect: () => void;
}

export function FloatingHud({
  visible,
  pinned,
  snap,
  session,
  telemetry,
  disconnected,
  scaleMode,
  pointerLocked,
  inputGrabbed,
  isFullscreen,
  transportKind,
  onMouseEnter,
  onMouseLeave,
  onTogglePin,
  onSnapChange,
  onToggleScale,
  onToggleInputGrab,
  onSyncClipboard,
  onRequestKeyframe,
  onToggleFullscreen,
  onDisconnect,
}: FloatingHudProps) {
  const [showDetails, setShowDetails] = useState(false);

  const activePath = disconnected ? 'disconnected' : (telemetry?.path ?? session.path);
  const pathMeta = getLinkPathMeta(activePath);
  const rttMs = telemetry?.rttMs ?? session.rttMs;
  const fps = telemetry ? Math.round(telemetry.fps) : 0;
  const bitrateKbps = telemetry?.bitrateKbps ?? 0;

  const snapAlignClass =
    snap === 'left'
      ? 'justify-start pl-3'
      : snap === 'right'
        ? 'justify-end pr-3'
        : 'justify-center';

  const grabActive = pointerLocked || inputGrabbed;

  return (
    <div
      className={`pointer-events-none fixed inset-x-0 top-0 z-40 flex ${snapAlignClass}`}
    >
      {/* Top hover trigger strip + collapsed handle */}
      <div
        className="pointer-events-auto flex flex-col items-center pt-1.5"
        onMouseEnter={onMouseEnter}
        onMouseLeave={() => {
          setShowDetails(false);
          onMouseLeave();
        }}
      >
        {!visible && !pinned ? (
          <button
            type="button"
            onClick={onMouseEnter}
            title="Show Vireo HUD (Ctrl+Alt+Shift+M)"
            className="group flex h-3.5 items-center justify-center px-6"
          >
            <span className="flex h-1 w-12 items-center justify-center rounded-full bg-white/25 transition group-hover:w-16 group-hover:bg-white/50">
              <span className={`h-1.5 w-1.5 rounded-full ${pathMeta.dotClass}`} />
            </span>
          </button>
        ) : (
          <div className="relative">
            {/* Floating Optical Pill */}
            <div className="hud-glass flex flex-wrap items-center gap-1 rounded-full px-2.5 py-1.5 text-xs text-[#F1F5F9]">
              {/* Link Path + Telemetry Readout */}
              <button
                type="button"
                onClick={() => setShowDetails((v) => !v)}
                className="flex items-center gap-2 rounded-full px-2 py-1 transition hover:bg-white/8"
                title="Click for connection telemetry details"
              >
                <LinkPathBadge path={activePath} compact />
                <span className="tabular-nums-mono text-[11px] text-[#CBD5E1]">
                  {rttMs}ms
                </span>
                <span className="text-white/20">·</span>
                <span className="tabular-nums-mono text-[11px] text-[#CBD5E1]">
                  {fps}fps
                </span>
                <span className="text-white/20">·</span>
                <span className="tabular-nums-mono text-[11px] text-[#94A3B8]">
                  {formatBitrate(bitrateKbps)}
                </span>
              </button>

              <div className="mx-0.5 h-4 w-px bg-white/10" />

              {/* Scale Mode (Fit / 1:1) */}
              <button
                type="button"
                onClick={onToggleScale}
                className="inline-flex items-center gap-1 rounded-full px-2 py-1 text-[11px] font-medium text-[#CBD5E1] transition hover:bg-white/10 hover:text-[#F1F5F9]"
                title="Toggle scaling: Fit to viewport vs 1:1 native pixels"
              >
                <Scaling className="h-3.5 w-3.5" />
                <span className="tabular-nums-mono">
                  {scaleMode === 'fit' ? 'Fit' : '1:1'}
                </span>
              </button>

              {/* Pointer Lock / Input Grab */}
              <button
                type="button"
                onClick={onToggleInputGrab}
                className={`inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[11px] font-medium transition ${
                  grabActive
                    ? 'bg-[#38BDF8]/20 text-[#38BDF8] ring-1 ring-[#38BDF8]/45'
                    : 'text-[#CBD5E1] hover:bg-white/10 hover:text-[#F1F5F9]'
                }`}
                title="Toggle Pointer Lock & Input Grab (Double-tap Right Ctrl to release)"
              >
                <MousePointerClick className="h-3.5 w-3.5" />
                <span>{grabActive ? 'Grabbed' : 'Grab'}</span>
              </button>

              {/* Clipboard Sync */}
              <button
                type="button"
                onClick={onSyncClipboard}
                className="rounded-full p-1.5 text-[#CBD5E1] transition hover:bg-white/10 hover:text-[#F1F5F9]"
                title="Send local clipboard text to host"
              >
                <ClipboardCopy className="h-3.5 w-3.5" />
              </button>

              {/* Keyframe Refresh */}
              <button
                type="button"
                onClick={onRequestKeyframe}
                className="rounded-full p-1.5 text-[#CBD5E1] transition hover:bg-white/10 hover:text-[#F1F5F9]"
                title="Request fresh keyframe (IDR)"
              >
                <RefreshCw className="h-3.5 w-3.5" />
              </button>

              {/* Fullscreen */}
              <button
                type="button"
                onClick={onToggleFullscreen}
                className="rounded-full p-1.5 text-[#CBD5E1] transition hover:bg-white/10 hover:text-[#F1F5F9]"
                title="Toggle Fullscreen (Ctrl+Alt+Shift+F)"
              >
                {isFullscreen ? (
                  <Minimize2 className="h-3.5 w-3.5" />
                ) : (
                  <Maximize2 className="h-3.5 w-3.5" />
                )}
              </button>

              <div className="mx-0.5 h-4 w-px bg-white/10" />

              {/* HUD Snap Controls */}
              <div className="hidden items-center gap-0.5 sm:flex">
                <button
                  type="button"
                  onClick={() => onSnapChange('left')}
                  className={`rounded-full p-1 transition ${
                    snap === 'left'
                      ? 'bg-white/15 text-[#F1F5F9]'
                      : 'text-[#64748B] hover:text-[#CBD5E1]'
                  }`}
                  title="Snap HUD left"
                >
                  <AlignLeft className="h-3 w-3" />
                </button>
                <button
                  type="button"
                  onClick={() => onSnapChange('center')}
                  className={`rounded-full p-1 transition ${
                    snap === 'center'
                      ? 'bg-white/15 text-[#F1F5F9]'
                      : 'text-[#64748B] hover:text-[#CBD5E1]'
                  }`}
                  title="Snap HUD center"
                >
                  <AlignCenter className="h-3 w-3" />
                </button>
                <button
                  type="button"
                  onClick={() => onSnapChange('right')}
                  className={`rounded-full p-1 transition ${
                    snap === 'right'
                      ? 'bg-white/15 text-[#F1F5F9]'
                      : 'text-[#64748B] hover:text-[#CBD5E1]'
                  }`}
                  title="Snap HUD right"
                >
                  <AlignRight className="h-3 w-3" />
                </button>
              </div>

              {/* Pin HUD */}
              <button
                type="button"
                onClick={onTogglePin}
                className={`rounded-full p-1.5 transition ${
                  pinned
                    ? 'bg-white/15 text-[#38BDF8]'
                    : 'text-[#94A3B8] hover:bg-white/10 hover:text-[#F1F5F9]'
                }`}
                title={pinned ? 'Unpin HUD (auto-hide)' : 'Pin HUD visible'}
              >
                {pinned ? <Pin className="h-3.5 w-3.5" /> : <PinOff className="h-3.5 w-3.5" />}
              </button>

              {/* One-click Red Disconnect */}
              <button
                type="button"
                onClick={onDisconnect}
                className="ml-0.5 inline-flex items-center gap-1 rounded-full bg-[#EF4444] px-2.5 py-1 text-[11px] font-semibold text-white transition hover:bg-[#DC2626]"
                title="Disconnect immediately (Ctrl+Alt+Shift+Q)"
              >
                <Power className="h-3 w-3" />
                <span>Disconnect</span>
              </button>
            </div>

            {/* Expandable Telemetry Popover */}
            {showDetails && (
              <div className="hud-glass mt-2 w-72 rounded-xl p-3.5 text-xs">
                <div className="flex items-center justify-between border-b border-white/10 pb-2">
                  <div>
                    <div className="font-semibold text-[#F1F5F9]">{session.peerName}</div>
                    <div className="tabular-nums-mono text-[11px] text-[#94A3B8]">
                      {session.deviceCode}
                    </div>
                  </div>
                  <LinkPathBadge path={activePath} />
                </div>

                <dl className="mt-2.5 grid grid-cols-2 gap-x-3 gap-y-1.5 text-[11px]">
                  <dt className="text-[#94A3B8]">Resolution</dt>
                  <dd className="tabular-nums-mono text-right text-[#F1F5F9]">
                    {telemetry && telemetry.width > 0
                      ? `${telemetry.width}×${telemetry.height}`
                      : '—'}
                  </dd>

                  <dt className="text-[#94A3B8]">Codec</dt>
                  <dd className="tabular-nums-mono text-right uppercase text-[#F1F5F9]">
                    {telemetry?.codec ?? '—'}
                  </dd>

                  <dt className="text-[#94A3B8]">Bitrate / Cap</dt>
                  <dd className="tabular-nums-mono text-right text-[#F1F5F9]">
                    {formatBitrate(bitrateKbps)} /{' '}
                    {formatBitrate(
                      telemetry?.bitrateCapKbps || session.negotiatedMaxBitrateKbps
                    )}
                  </dd>

                  <dt className="text-[#94A3B8]">Dropped Frames</dt>
                  <dd className="tabular-nums-mono text-right text-[#F1F5F9]">
                    {telemetry?.droppedFrames ?? 0}
                  </dd>

                  <dt className="text-[#94A3B8]">Transport</dt>
                  <dd className="tabular-nums-mono text-right text-[#38BDF8]">
                    {transportKind === 'websocket' ? 'WS + WebCodecs' : 'WebRTC'}
                  </dd>
                </dl>

                <div className="mt-2.5 border-t border-white/8 pt-2 text-[10px] text-[#64748B]">
                  Escape grab: double-tap <span className="tabular-nums-mono text-[#94A3B8]">Right Ctrl</span>
                </div>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
