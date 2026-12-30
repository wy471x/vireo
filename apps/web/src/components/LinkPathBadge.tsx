import type { LinkPath } from '../types';

export interface LinkPathMeta {
  label: string;
  shortLabel: string;
  dotClass: string;
  textClass: string;
  description: string;
}

export function getLinkPathMeta(path: LinkPath | 'disconnected'): LinkPathMeta {
  switch (path) {
    case 'lan_direct':
      return {
        label: 'LAN Direct',
        shortLabel: 'LAN',
        dotClass: 'bg-[#22C55E] shadow-[0_0_8px_rgba(34,197,94,0.65)]',
        textClass: 'text-[#22C55E]',
        description: 'Direct local network QUIC connection',
      };
    case 'p2p_direct':
      return {
        label: 'P2P Direct',
        shortLabel: 'P2P',
        dotClass: 'bg-[#06B6D4] shadow-[0_0_8px_rgba(6,182,212,0.65)]',
        textClass: 'text-[#06B6D4]',
        description: 'Direct hole-punched QUIC connection',
      };
    case 'relay':
      return {
        label: 'Relay ≤4.9 Mbps',
        shortLabel: 'Relay',
        dotClass: 'bg-[#F59E0B] shadow-[0_0_8px_rgba(245,158,11,0.65)]',
        textClass: 'text-[#F59E0B]',
        description: 'Encrypted relay fallback (≤4.9 Mbps cap; upgrades to P2P automatically)',
      };
    case 'disconnected':
    default:
      return {
        label: 'Disconnected',
        shortLabel: 'Offline',
        dotClass: 'bg-[#EF4444] shadow-[0_0_8px_rgba(239,68,68,0.65)]',
        textClass: 'text-[#EF4444]',
        description: 'Session disconnected',
      };
  }
}

interface LinkPathBadgeProps {
  path: LinkPath | 'disconnected';
  compact?: boolean;
}

export function LinkPathBadge({ path, compact = false }: LinkPathBadgeProps) {
  const meta = getLinkPathMeta(path);
  return (
    <span
      className="inline-flex items-center gap-1.5"
      title={meta.description}
    >
      <span className={`inline-block h-2 w-2 rounded-full ${meta.dotClass}`} />
      <span className={`text-xs font-semibold tracking-wide ${meta.textClass}`}>
        {compact ? meta.shortLabel : meta.label}
      </span>
    </span>
  );
}
