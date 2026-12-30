import { RotateCcw, Server, Sliders, X } from 'lucide-react';
import type { ModifierMapping, TransportKind, VireoSettings } from '../types';
import { defaultGatewayWsUrl } from '../utils/deviceCode';

interface SettingsDrawerProps {
  open: boolean;
  settings: VireoSettings;
  onChange: (next: VireoSettings) => void;
  onClose: () => void;
}

const BITRATE_OPTIONS: Array<{ label: string; value: number; hint: string }> = [
  { label: 'Auto (Adaptive)', value: 0, hint: 'Host default (Relay capped ≤4.9 Mbps)' },
  { label: '4.9 Mbps', value: 4900, hint: 'Low-bandwidth / Relay saver' },
  { label: '12 Mbps', value: 12000, hint: '1080p60 balanced' },
  { label: '25 Mbps', value: 25000, hint: '1440p60 crisp' },
  { label: '50 Mbps', value: 50000, hint: 'High-FPS / 4K LAN' },
];

export function SettingsDrawer({
  open,
  settings,
  onChange,
  onClose,
}: SettingsDrawerProps) {
  if (!open) return null;

  const update = <K extends keyof VireoSettings>(key: K, value: VireoSettings[K]) => {
    onChange({ ...settings, [key]: value });
  };

  return (
    <div className="fixed inset-0 z-50 flex justify-end bg-black/60 backdrop-blur-xs">
      <div
        className="fixed inset-0"
        onClick={onClose}
        aria-hidden="true"
      />
      <aside className="relative z-10 flex h-full w-full max-w-md flex-col border-l border-white/10 bg-[#14171D] shadow-2xl">
        <div className="flex items-center justify-between border-b border-white/10 px-5 py-4">
          <div className="flex items-center gap-2.5">
            <Sliders className="h-4 w-4 text-[#38BDF8]" />
            <h2 className="text-sm font-semibold tracking-wide text-[#F1F5F9]">
              Connection &amp; Input Settings
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1.5 text-[#94A3B8] transition hover:bg-white/10 hover:text-[#F1F5F9]"
            aria-label="Close settings"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex-1 space-y-6 overflow-y-auto px-5 py-5">
          {/* Network & Self-Hosting */}
          <section className="space-y-3.5">
            <div className="flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-[#94A3B8]">
              <Server className="h-3.5 w-3.5 text-[#38BDF8]" />
              <span>Gateway &amp; Self-Hosting</span>
            </div>

            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <label
                  htmlFor="gateway-ws-url"
                  className="text-xs font-medium text-[#CBD5E1]"
                >
                  Gateway WebSocket URL
                </label>
                <button
                  type="button"
                  onClick={() => update('gatewayWsUrl', defaultGatewayWsUrl())}
                  className="inline-flex items-center gap-1 text-[11px] text-[#38BDF8] hover:text-[#7DD3FC]"
                >
                  <RotateCcw className="h-3 w-3" />
                  Default origin
                </button>
              </div>
              <input
                id="gateway-ws-url"
                type="text"
                value={settings.gatewayWsUrl}
                onChange={(e) => update('gatewayWsUrl', e.target.value)}
                placeholder={defaultGatewayWsUrl()}
                className="tabular-nums-mono w-full rounded-lg border border-white/10 bg-[#090B0E] px-3 py-2 text-xs text-[#F1F5F9] placeholder-[#64748B] focus:border-[#38BDF8] focus:outline-none"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="coord-url"
                className="text-xs font-medium text-[#CBD5E1]"
              >
                Coordinator URL <span className="text-[#64748B]">(optional override)</span>
              </label>
              <input
                id="coord-url"
                type="text"
                value={settings.coordUrl}
                onChange={(e) => update('coordUrl', e.target.value)}
                placeholder="Use gateway default (e.g. https://coord.example.com)"
                className="tabular-nums-mono w-full rounded-lg border border-white/10 bg-[#090B0E] px-3 py-2 text-xs text-[#F1F5F9] placeholder-[#64748B] focus:border-[#38BDF8] focus:outline-none"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="relay-url"
                className="text-xs font-medium text-[#CBD5E1]"
              >
                Custom iroh Relay URL <span className="text-[#64748B]">(optional)</span>
              </label>
              <input
                id="relay-url"
                type="text"
                value={settings.relayUrl}
                onChange={(e) => update('relayUrl', e.target.value)}
                placeholder="https://relay.example.com or 'disabled' for LAN-only"
                className="tabular-nums-mono w-full rounded-lg border border-white/10 bg-[#090B0E] px-3 py-2 text-xs text-[#F1F5F9] placeholder-[#64748B] focus:border-[#38BDF8] focus:outline-none"
              />
            </div>

            <label className="flex cursor-pointer items-center justify-between rounded-lg border border-white/10 bg-[#1B2028] px-3.5 py-2.5">
              <div>
                <div className="text-xs font-medium text-[#F1F5F9]">
                  Allow public n0 relay fallback
                </div>
                <div className="text-[11px] text-[#94A3B8]">
                  Fall back to global iroh relays if direct P2P / custom relay is unreachable
                </div>
              </div>
              <input
                type="checkbox"
                checked={settings.allowPublicRelay}
                onChange={(e) => update('allowPublicRelay', e.target.checked)}
                className="h-4 w-4 accent-[#38BDF8]"
              />
            </label>
          </section>

          {/* Video & Bitrate */}
          <section className="space-y-3">
            <div className="text-xs font-semibold uppercase tracking-wider text-[#94A3B8]">
              Stream Bitrate Cap
            </div>
            <div className="grid grid-cols-1 gap-2">
              {BITRATE_OPTIONS.map((opt) => {
                const active = settings.maxBitrateKbps === opt.value;
                return (
                  <button
                    key={opt.value}
                    type="button"
                    onClick={() => update('maxBitrateKbps', opt.value)}
                    className={`flex items-center justify-between rounded-lg border px-3.5 py-2 text-left transition ${
                      active
                        ? 'border-[#38BDF8]/60 bg-[#38BDF8]/12 text-[#F1F5F9]'
                        : 'border-white/8 bg-[#1B2028] text-[#CBD5E1] hover:border-white/20'
                    }`}
                  >
                    <span className="tabular-nums-mono text-xs font-semibold">
                      {opt.label}
                    </span>
                    <span className="text-[11px] text-[#94A3B8]">{opt.hint}</span>
                  </button>
                );
              })}
            </div>
          </section>

          {/* Keyboard Modifier Mapping */}
          <section className="space-y-3">
            <div className="text-xs font-semibold uppercase tracking-wider text-[#94A3B8]">
              Modifier Mapping
            </div>
            <div className="grid grid-cols-2 gap-2">
              {(
                [
                  {
                    id: 'passthrough',
                    title: 'Direct (Super)',
                    desc: 'Linux ↔ Linux native',
                  },
                  {
                    id: 'swap_cmd_ctrl',
                    title: 'Swap Cmd ↔ Ctrl',
                    desc: 'macOS → Linux ergonomic',
                  },
                ] as Array<{ id: ModifierMapping; title: string; desc: string }>
              ).map((mode) => {
                const active = settings.modifierMapping === mode.id;
                return (
                  <button
                    key={mode.id}
                    type="button"
                    onClick={() => update('modifierMapping', mode.id)}
                    className={`rounded-lg border px-3 py-2.5 text-left transition ${
                      active
                        ? 'border-[#38BDF8]/60 bg-[#38BDF8]/12'
                        : 'border-white/8 bg-[#1B2028] hover:border-white/20'
                    }`}
                  >
                    <div className="text-xs font-semibold text-[#F1F5F9]">{mode.title}</div>
                    <div className="mt-0.5 text-[11px] text-[#94A3B8]">{mode.desc}</div>
                  </button>
                );
              })}
            </div>
          </section>

          {/* Transport Adapter */}
          <section className="space-y-3">
            <div className="text-xs font-semibold uppercase tracking-wider text-[#94A3B8]">
              Transport Adapter
            </div>
            <div className="grid grid-cols-2 gap-2">
              {(
                [
                  {
                    id: 'websocket',
                    title: 'WebSocket + WebCodecs',
                    desc: 'Active M3 bridge',
                  },
                  {
                    id: 'webrtc',
                    title: 'WebRTC DataChannel',
                    desc: 'Direct browser P2P (stub)',
                  },
                ] as Array<{ id: TransportKind; title: string; desc: string }>
              ).map((t) => {
                const active = settings.transportKind === t.id;
                return (
                  <button
                    key={t.id}
                    type="button"
                    onClick={() => update('transportKind', t.id)}
                    className={`rounded-lg border px-3 py-2.5 text-left transition ${
                      active
                        ? 'border-[#38BDF8]/60 bg-[#38BDF8]/12'
                        : 'border-white/8 bg-[#1B2028] hover:border-white/20'
                    }`}
                  >
                    <div className="text-xs font-semibold text-[#F1F5F9]">{t.title}</div>
                    <div className="mt-0.5 text-[11px] text-[#94A3B8]">{t.desc}</div>
                  </button>
                );
              })}
            </div>
          </section>
        </div>

        <div className="border-t border-white/10 px-5 py-3.5 text-right">
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg bg-[#38BDF8] px-4 py-2 text-xs font-semibold text-[#090B0E] transition hover:bg-[#7DD3FC]"
          >
            Done
          </button>
        </div>
      </aside>
    </div>
  );
}
