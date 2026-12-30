import { useState } from 'react';
import {
  AlertTriangle,
  ArrowRight,
  Check,
  Clock,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  Monitor,
  Settings,
  Trash2,
  X,
} from 'lucide-react';
import type { ConnectionProgress, RecentDevice, VireoSettings } from '../types';
import {
  formatDeviceCode,
  formatRelativeTime,
  parseDeviceInput,
} from '../utils/deviceCode';
import { checkWebCodecsSupport } from '../video/WebCodecsRenderer';
import { LinkPathBadge } from './LinkPathBadge';

interface HomeViewProps {
  settings: VireoSettings;
  recentDevices: RecentDevice[];
  isConnecting: boolean;
  progress: ConnectionProgress | null;
  errorMessage: string | null;
  onConnect: (params: {
    code: string;
    pin?: string;
    coordUrl?: string;
    relayUrl?: string;
  }) => void;
  onCancelConnect: () => void;
  onRemoveRecent: (code: string) => void;
  onOpenSettings: () => void;
}

const PROGRESS_STEPS = [
  { step: 1, label: 'Resolve 9-digit code' },
  { step: 2, label: 'Probe LAN / P2P / Relay' },
  { step: 3, label: 'Authenticate & PIN proof' },
  { step: 4, label: 'Decode first video frame' },
];

export function HomeView({
  settings,
  recentDevices,
  isConnecting,
  progress,
  errorMessage,
  onConnect,
  onCancelConnect,
  onRemoveRecent,
  onOpenSettings,
}: HomeViewProps) {
  const [codeInput, setCodeInput] = useState('');
  const [pinInput, setPinInput] = useState('');
  const [showPin, setShowPin] = useState(false);
  const [linkOverrides, setLinkOverrides] = useState<{
    coordUrl?: string;
    relayUrl?: string;
  }>({});

  const parsed = parseDeviceInput(codeInput);
  const webCodecs = checkWebCodecsSupport();

  const handleCodeChange = (raw: string) => {
    const next = parseDeviceInput(raw);
    setCodeInput(next.formatted);
    if (next.coordUrl || next.relayUrl) {
      setLinkOverrides({ coordUrl: next.coordUrl, relayUrl: next.relayUrl });
    } else if (next.digits.length === 0) {
      setLinkOverrides({});
    }
  };

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!parsed.isComplete || isConnecting) return;
    onConnect({
      code: parsed.formatted,
      pin: pinInput.trim() || undefined,
      coordUrl: linkOverrides.coordUrl || settings.coordUrl || undefined,
      relayUrl: linkOverrides.relayUrl || settings.relayUrl || undefined,
    });
  };

  const handleQuickConnect = (device: RecentDevice) => {
    if (isConnecting) return;
    setCodeInput(formatDeviceCode(device.code));
    onConnect({
      code: formatDeviceCode(device.code),
      pin: pinInput.trim() || undefined,
      coordUrl: device.coordUrl || settings.coordUrl || undefined,
      relayUrl: device.relayUrl || settings.relayUrl || undefined,
    });
  };

  return (
    <div className="flex min-h-full flex-col bg-[#090B0E] text-[#F1F5F9]">
      {/* Minimal Top Bar */}
      <header className="flex h-14 items-center justify-between border-b border-white/8 bg-[#14171D]/80 px-5 backdrop-blur-md">
        <div className="flex items-center gap-3">
          <img
            src="/vireo-logo.jpeg"
            alt="Vireo"
            className="h-7 w-7 rounded-md border border-white/10 object-cover"
          />
          <div className="flex items-baseline gap-2">
            <span className="text-sm font-semibold tracking-tight text-[#F1F5F9]">
              Vireo
            </span>
            <span className="tabular-nums-mono rounded bg-white/6 px-1.5 py-0.5 text-[10px] font-medium text-[#94A3B8]">
              WEB
            </span>
          </div>
        </div>

        <div className="flex items-center gap-2.5">
          <span
            className={`hidden items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] sm:inline-flex ${
              webCodecs.supported
                ? 'border-[#22C55E]/25 bg-[#22C55E]/10 text-[#22C55E]'
                : 'border-[#F59E0B]/30 bg-[#F59E0B]/10 text-[#F59E0B]'
            }`}
          >
            <span
              className={`h-1.5 w-1.5 rounded-full ${
                webCodecs.supported ? 'bg-[#22C55E]' : 'bg-[#F59E0B]'
              }`}
            />
            {webCodecs.supported ? 'WebCodecs Ready' : 'WebCodecs Unavailable'}
          </span>

          <button
            type="button"
            onClick={onOpenSettings}
            className="inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1B2028] px-3 py-1.5 text-xs font-medium text-[#CBD5E1] transition hover:border-white/20 hover:text-[#F1F5F9]"
          >
            <Settings className="h-3.5 w-3.5" />
            <span>Settings</span>
          </button>
        </div>
      </header>

      {/* Main Content */}
      <main className="mx-auto flex w-full max-w-2xl flex-1 flex-col justify-center px-5 py-10">
        {!webCodecs.supported && (
          <div className="mb-6 flex items-start gap-3 rounded-xl border border-[#F59E0B]/30 bg-[#F59E0B]/10 px-4 py-3 text-xs text-[#FDE68A]">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-[#F59E0B]" />
            <div>
              <div className="font-semibold text-[#FEF3C7]">
                Hardware video decoding unavailable in this browser context
              </div>
              <p className="mt-0.5 text-[#FDE68A]/85">{webCodecs.reason}</p>
            </div>
          </div>
        )}

        {/* Hero Pairing Card */}
        <section className="rounded-2xl border border-white/10 bg-[#14171D] p-6 shadow-2xl">
          <div className="mb-5">
            <h1 className="text-lg font-semibold tracking-tight text-[#F1F5F9]">
              Connect to a Vireo Host
            </h1>
            <p className="mt-1 text-xs text-[#94A3B8]">
              Zero-install control for Linux &amp; macOS hosts. Paste a 9-digit device code or{' '}
              <span className="tabular-nums-mono text-[#CBD5E1]">vireo://</span> link.
            </p>
          </div>

          <form onSubmit={handleSubmit} className="space-y-4">
            <div className="flex flex-col gap-3 sm:flex-row">
              <div className="relative flex-1">
                <input
                  type="text"
                  inputMode="numeric"
                  autoFocus
                  autoComplete="off"
                  spellCheck={false}
                  disabled={isConnecting}
                  value={codeInput}
                  onChange={(e) => handleCodeChange(e.target.value)}
                  placeholder="482-910-374"
                  aria-label="9-digit device code"
                  className="tabular-nums-mono w-full rounded-xl border border-white/12 bg-[#090B0E] px-4 py-3.5 text-2xl font-bold tracking-[0.14em] text-[#F1F5F9] placeholder-[#475569] transition focus:border-[#38BDF8] focus:ring-2 focus:ring-[#38BDF8]/20 focus:outline-none disabled:opacity-60"
                />
                {codeInput && !isConnecting && (
                  <button
                    type="button"
                    onClick={() => {
                      setCodeInput('');
                      setLinkOverrides({});
                    }}
                    className="absolute top-1/2 right-3 -translate-y-1/2 rounded-md p-1 text-[#64748B] hover:bg-white/8 hover:text-[#CBD5E1]"
                    aria-label="Clear device code"
                  >
                    <X className="h-4 w-4" />
                  </button>
                )}
              </div>

              <button
                type="submit"
                disabled={!parsed.isComplete || isConnecting}
                className="inline-flex items-center justify-center gap-2 rounded-xl bg-[#38BDF8] px-6 py-3.5 text-sm font-semibold text-[#090B0E] transition hover:bg-[#7DD3FC] disabled:cursor-not-allowed disabled:bg-[#38BDF8]/30 disabled:text-[#090B0E]/60"
              >
                {isConnecting ? (
                  <>
                    <Loader2 className="h-4 w-4 animate-spin" />
                    <span>Connecting</span>
                  </>
                ) : (
                  <>
                    <span>Connect</span>
                    <ArrowRight className="h-4 w-4" />
                  </>
                )}
              </button>
            </div>

            {/* Optional PIN row */}
            <div className="flex flex-wrap items-center gap-3">
              <div className="relative flex-1 min-w-[200px]">
                <KeyRound className="pointer-events-none absolute top-1/2 left-3 h-3.5 w-3.5 -translate-y-1/2 text-[#64748B]" />
                <input
                  type={showPin ? 'text' : 'password'}
                  autoComplete="off"
                  disabled={isConnecting}
                  value={pinInput}
                  onChange={(e) => setPinInput(e.target.value)}
                  placeholder="Access PIN (optional — leave blank if host has no PIN)"
                  className="tabular-nums-mono w-full rounded-lg border border-white/10 bg-[#090B0E] py-2 pr-9 pl-9 text-xs text-[#F1F5F9] placeholder-[#64748B] focus:border-[#38BDF8] focus:outline-none disabled:opacity-60"
                />
                <button
                  type="button"
                  onClick={() => setShowPin((v) => !v)}
                  className="absolute top-1/2 right-2.5 -translate-y-1/2 text-[#64748B] hover:text-[#CBD5E1]"
                  aria-label={showPin ? 'Hide PIN' : 'Show PIN'}
                >
                  {showPin ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
                </button>
              </div>
            </div>

            {(linkOverrides.coordUrl || linkOverrides.relayUrl) && (
              <div className="flex flex-wrap items-center gap-2 rounded-lg border border-[#38BDF8]/25 bg-[#38BDF8]/8 px-3 py-2 text-[11px] text-[#7DD3FC]">
                <span className="font-semibold">Detected from vireo:// link:</span>
                {linkOverrides.coordUrl && (
                  <span className="tabular-nums-mono rounded bg-black/30 px-1.5 py-0.5">
                    coord={linkOverrides.coordUrl}
                  </span>
                )}
                {linkOverrides.relayUrl && (
                  <span className="tabular-nums-mono rounded bg-black/30 px-1.5 py-0.5">
                    relay={linkOverrides.relayUrl}
                  </span>
                )}
              </div>
            )}
          </form>

          {/* Inline 4-step Connection Progress */}
          {isConnecting && progress && (
            <div className="mt-5 rounded-xl border border-white/10 bg-[#090B0E]/90 p-4">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2 text-xs font-medium text-[#F1F5F9]">
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-[#38BDF8]" />
                  <span>{progress.message}</span>
                </div>
                <button
                  type="button"
                  onClick={onCancelConnect}
                  className="rounded-md border border-white/10 px-2.5 py-1 text-[11px] font-medium text-[#94A3B8] transition hover:border-white/25 hover:text-[#F1F5F9]"
                >
                  Cancel (Esc)
                </button>
              </div>

              <div className="mt-3.5 grid grid-cols-2 gap-2 sm:grid-cols-4">
                {PROGRESS_STEPS.map((item) => {
                  const done = progress.step > item.step;
                  const active = progress.step === item.step;
                  return (
                    <div
                      key={item.step}
                      className={`flex items-center gap-2 rounded-lg border px-2.5 py-2 text-[11px] transition ${
                        done
                          ? 'border-[#22C55E]/30 bg-[#22C55E]/10 text-[#86EFAC]'
                          : active
                            ? 'border-[#38BDF8]/50 bg-[#38BDF8]/12 text-[#E0F2FE]'
                            : 'border-white/6 bg-[#14171D] text-[#64748B]'
                      }`}
                    >
                      <span className="tabular-nums-mono flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-black/30 text-[10px] font-bold">
                        {done ? <Check className="h-2.5 w-2.5 text-[#22C55E]" /> : item.step}
                      </span>
                      <span className="truncate">{item.label}</span>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {/* Inline Error */}
          {errorMessage && !isConnecting && (
            <div className="mt-4 flex items-start gap-2.5 rounded-xl border border-[#EF4444]/35 bg-[#EF4444]/10 px-3.5 py-3 text-xs text-[#FCA5A5]">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-[#EF4444]" />
              <div className="flex-1">{errorMessage}</div>
            </div>
          )}
        </section>

        {/* Recent Devices */}
        {recentDevices.length > 0 && (
          <section className="mt-7">
            <div className="mb-3 flex items-center justify-between">
              <h2 className="text-xs font-semibold uppercase tracking-wider text-[#94A3B8]">
                Recent Devices
              </h2>
              <span className="tabular-nums-mono text-[11px] text-[#64748B]">
                {recentDevices.length} saved locally
              </span>
            </div>

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              {recentDevices.map((device) => (
                <div
                  key={device.code}
                  className="group relative flex items-center justify-between rounded-xl border border-white/8 bg-[#14171D] p-3.5 transition hover:border-[#38BDF8]/40 hover:bg-[#1B2028]"
                >
                  <button
                    type="button"
                    disabled={isConnecting}
                    onClick={() => handleQuickConnect(device)}
                    className="flex flex-1 items-start gap-3 text-left disabled:opacity-60"
                  >
                    <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-white/8 bg-[#090B0E] text-[#38BDF8]">
                      <Monitor className="h-4 w-4" />
                    </div>
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-sm font-medium text-[#F1F5F9]">
                        {device.name}
                      </div>
                      <div className="tabular-nums-mono mt-0.5 text-xs text-[#94A3B8]">
                        {formatDeviceCode(device.code)}
                      </div>
                      <div className="mt-1.5 flex items-center gap-3 text-[11px] text-[#64748B]">
                        <LinkPathBadge path={device.lastPath} compact />
                        <span className="inline-flex items-center gap-1">
                          <Clock className="h-3 w-3" />
                          {formatRelativeTime(device.lastConnectedAt)}
                        </span>
                      </div>
                    </div>
                  </button>

                  <button
                    type="button"
                    onClick={() => onRemoveRecent(device.code)}
                    className="ml-2 rounded-md p-1.5 text-[#64748B] opacity-0 transition group-hover:opacity-100 hover:bg-[#EF4444]/15 hover:text-[#EF4444]"
                    title="Remove from recent devices"
                    aria-label={`Remove ${device.name}`}
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              ))}
            </div>
          </section>
        )}

        <footer className="mt-8 flex flex-wrap items-center justify-between gap-2 text-[11px] text-[#64748B]">
          <span>End-to-end encrypted via iroh Ed25519 QUIC</span>
          <span className="tabular-nums-mono">
            Gateway: {settings.gatewayWsUrl}
          </span>
        </footer>
      </main>
    </div>
  );
}
