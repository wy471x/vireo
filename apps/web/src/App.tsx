import { useCallback, useEffect, useRef, useState } from 'react';
import { ControlCanvas } from './components/ControlCanvas';
import { HomeView } from './components/HomeView';
import { SettingsDrawer } from './components/SettingsDrawer';
import { createTransportAdapter, type TransportAdapter } from './transport';
import type {
  ConnectionProgress,
  EncodedVideoPacket,
  LinkTelemetry,
  RecentDevice,
  RemoteInputEvent,
  SessionInfo,
  VireoSettings,
} from './types';
import { parseDeviceInput } from './utils/deviceCode';
import {
  loadRecentDevices,
  loadSettings,
  removeRecentDevice,
  saveSettings,
  upsertRecentDevice,
} from './utils/storage';

interface LastConnectParams {
  code: string;
  pin?: string;
  coordUrl?: string;
  relayUrl?: string;
}

export function App() {
  const [settings, setSettings] = useState<VireoSettings>(() => loadSettings());
  const [recentDevices, setRecentDevices] = useState<RecentDevice[]>(() =>
    loadRecentDevices()
  );
  const [settingsOpen, setSettingsOpen] = useState(false);

  const [isConnecting, setIsConnecting] = useState(false);
  const [progress, setProgress] = useState<ConnectionProgress | null>(null);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const [session, setSession] = useState<SessionInfo | null>(null);
  const [telemetry, setTelemetry] = useState<LinkTelemetry | null>(null);
  const [disconnectedReason, setDisconnectedReason] = useState<string | null>(null);
  const [toastMessage, setToastMessage] = useState<string | null>(null);

  const adapterRef = useRef<TransportAdapter | null>(null);
  const frameSinkRef = useRef<((packet: EncodedVideoPacket) => void) | null>(null);
  const pendingFramesRef = useRef<EncodedVideoPacket[]>([]);
  const lastConnectRef = useRef<LastConnectParams | null>(null);
  const toastTimerRef = useRef<number | null>(null);
  const sessionRef = useRef<SessionInfo | null>(null);
  sessionRef.current = session;

  const showToast = useCallback((msg: string) => {
    setToastMessage(msg);
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
    }
    toastTimerRef.current = window.setTimeout(() => {
      setToastMessage(null);
    }, 2200);
  }, []);

  const handleSettingsChange = useCallback((next: VireoSettings) => {
    setSettings(next);
    saveSettings(next);
  }, []);

  const registerFrameSink = useCallback(
    (sink: ((packet: EncodedVideoPacket) => void) | null) => {
      frameSinkRef.current = sink;
      if (sink && pendingFramesRef.current.length > 0) {
        const queued = pendingFramesRef.current;
        pendingFramesRef.current = [];
        for (const pkt of queued) {
          sink(pkt);
        }
      }
    },
    []
  );

  const tearDownAdapter = useCallback((reason?: string) => {
    if (adapterRef.current) {
      adapterRef.current.disconnect(reason);
      adapterRef.current = null;
    }
    pendingFramesRef.current = [];
  }, []);

  const handleDisconnectToHome = useCallback(() => {
    tearDownAdapter('User disconnected');
    if (document.pointerLockElement) {
      document.exitPointerLock();
    }
    if (document.fullscreenElement) {
      document.exitFullscreen?.().catch(() => {});
    }
    setIsConnecting(false);
    setProgress(null);
    setSession(null);
    setTelemetry(null);
    setDisconnectedReason(null);
  }, [tearDownAdapter]);

  const startConnect = useCallback(
    async (params: LastConnectParams) => {
      tearDownAdapter('Starting new connection');
      lastConnectRef.current = params;
      setIsConnecting(true);
      setErrorMessage(null);
      setDisconnectedReason(null);
      setTelemetry(null);
      setProgress({
        step: 1,
        total: 4,
        stage: 'resolving',
        message: 'Connecting to Vireo gateway…',
      });

      const adapter = createTransportAdapter(settings.transportKind);
      adapterRef.current = adapter;

      try {
        await adapter.connect(
          {
            code: params.code,
            pin: params.pin,
            gatewayWsUrl: settings.gatewayWsUrl,
            coordUrl: params.coordUrl,
            relayUrl: params.relayUrl,
            allowPublicRelay: settings.allowPublicRelay,
            maxBitrateKbps: settings.maxBitrateKbps > 0 ? settings.maxBitrateKbps : undefined,
          },
          {
            onProgress: (p) => {
              setProgress(p);
            },
            onConnected: (info) => {
              setIsConnecting(false);
              setSession(info);
              setDisconnectedReason(null);
              const parsed = parseDeviceInput(info.deviceCode);
              const updated = upsertRecentDevice({
                code: parsed.digits,
                name: info.peerName,
                lastPath: info.path,
                lastConnectedAt: Date.now(),
                coordUrl: params.coordUrl,
                relayUrl: params.relayUrl,
              });
              setRecentDevices(updated);
            },
            onVideoFrame: (frame) => {
              if (frameSinkRef.current) {
                frameSinkRef.current(frame);
              } else {
                // Buffer early keyframes while ControlCanvas mounts.
                if (frame.isKeyframe) {
                  pendingFramesRef.current = [frame];
                } else if (pendingFramesRef.current.length > 0 && pendingFramesRef.current.length < 4) {
                  pendingFramesRef.current.push(frame);
                }
              }
            },
            onLinkStats: (stats) => {
              setTelemetry(stats);
            },
            onClipboard: (text) => {
              if (navigator.clipboard?.writeText) {
                navigator.clipboard
                  .writeText(text)
                  .then(() => showToast('Updated local clipboard from host'))
                  .catch(() => showToast('Host sent clipboard (browser write blocked)'));
              }
            },
            onError: (err) => {
              if (err.fatal) {
                setIsConnecting(false);
                if (sessionRef.current) {
                  setDisconnectedReason(err.message);
                } else {
                  setErrorMessage(err.message);
                }
              } else {
                showToast(err.message);
              }
            },
            onDisconnected: (reason) => {
              setIsConnecting(false);
              if (sessionRef.current) {
                setDisconnectedReason(reason);
              } else if (reason && reason !== 'User disconnected' && reason !== 'Starting new connection') {
                setErrorMessage(reason);
              }
            },
          }
        );
      } catch (err) {
        setIsConnecting(false);
        const msg = err instanceof Error ? err.message : 'Connection failed';
        if (sessionRef.current) {
          setDisconnectedReason(msg);
        } else {
          setErrorMessage(msg);
        }
      }
    },
    [settings, showToast, tearDownAdapter]
  );

  // Cancel connecting with Escape on Home screen.
  useEffect(() => {
    if (!isConnecting || session) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        handleDisconnectToHome();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [handleDisconnectToHome, isConnecting, session]);

  // Cleanup on unmount.
  useEffect(() => {
    return () => {
      tearDownAdapter('Page closed');
    };
  }, [tearDownAdapter]);

  const handleSendInput = useCallback((event: RemoteInputEvent) => {
    adapterRef.current?.sendInput(event);
  }, []);

  const handleSendClipboard = useCallback((text: string) => {
    adapterRef.current?.sendClipboard(text);
  }, []);

  const handleRequestKeyframe = useCallback(() => {
    adapterRef.current?.requestKeyframe();
  }, []);

  const handleReconnect = useCallback(() => {
    if (lastConnectRef.current) {
      void startConnect(lastConnectRef.current);
    } else {
      handleDisconnectToHome();
    }
  }, [handleDisconnectToHome, startConnect]);

  const handleRemoveRecent = useCallback((code: string) => {
    setRecentDevices(removeRecentDevice(code));
  }, []);

  return (
    <>
      {session ? (
        <ControlCanvas
          session={session}
          telemetry={telemetry}
          modifierMapping={settings.modifierMapping}
          transportKind={settings.transportKind}
          disconnectedReason={disconnectedReason}
          onSendInput={handleSendInput}
          onSendClipboard={handleSendClipboard}
          onRequestKeyframe={handleRequestKeyframe}
          onReconnect={handleReconnect}
          onDisconnect={handleDisconnectToHome}
          registerFrameSink={registerFrameSink}
          toastMessage={toastMessage}
          onToast={showToast}
        />
      ) : (
        <HomeView
          settings={settings}
          recentDevices={recentDevices}
          isConnecting={isConnecting}
          progress={progress}
          errorMessage={errorMessage}
          onConnect={(p) => void startConnect(p)}
          onCancelConnect={handleDisconnectToHome}
          onRemoveRecent={handleRemoveRecent}
          onOpenSettings={() => setSettingsOpen(true)}
        />
      )}

      <SettingsDrawer
        open={settingsOpen}
        settings={settings}
        onChange={handleSettingsChange}
        onClose={() => setSettingsOpen(false)}
      />
    </>
  );
}

export default App;
