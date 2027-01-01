import { oneClick, useUnsteady } from './steady';
import { useState, type ReactNode } from 'react';
import { Shield, X, ChevronRight, ArrowRight, CheckCircle2 } from 'lucide-react';
import { AttentionRequest } from '../types/agentHq';
import {
  ExplicitImpactBadge,
  getRequestTypeMeta,
  RequestStatusIndicator,
} from './RequestStatusIndicator';
import { PrecisionCorners } from './ui/IndustrialPrimitives';
import { getUnresolvedRequests } from '../lib/attention';

interface AttentionCenterPopoverProps {
  requests: AttentionRequest[];
  selectedRequestId: string | null;
  onSelectRequest: (req: AttentionRequest) => void;
  onClose: () => void;
  onViewAllRequests: () => void;
  onAction?: (requestId: string, action: AttentionAction) => void;
  busy?: boolean;
  /** Below the list: notification settings. */
  footer?: ReactNode;
}

export type AttentionAction = 'approve_once' | 'reject' | 'acknowledge' | 'dismiss' | 'retry_now';

// Allowing is not offered here: this list does not hold what would be changed. The request is opened
// and decided where it can be read.
const ACTION_LABEL: Record<Exclude<AttentionAction, 'acknowledge' | 'approve_once'>, string> = {
  reject: 'Tolak',
  retry_now: 'Coba lagi',
  dismiss: 'Tandai sudah ditangani',
};

function validity(request: AttentionRequest): string {
  if (request.status === 'unknown') return 'Belum bisa dipastikan masih berlaku';
  return request.acknowledged ? 'Sudah dilihat, belum dijawab' : 'Menunggu Anda';
}

function AttentionRequestItem({
  request,
  isSelected,
  onSelect,
  onAction,
  busy,
}: {
  request: AttentionRequest;
  isSelected: boolean;
  onSelect: () => void;
  onAction?: (requestId: string, action: AttentionAction) => void;
  busy?: boolean;
}) {
  const typeMeta = getRequestTypeMeta(request.type);
  const offered =
    request.status === 'pending'
      ? (Object.keys(ACTION_LABEL) as (keyof typeof ACTION_LABEL)[]).filter((a) =>
          request.actions?.includes(a),
        )
      : [];
  const button =
    'rounded-md border border-hq-gunmetal/70 px-2 py-1 text-[11.5px] font-medium text-hq-platinum hover:bg-hq-steel disabled:opacity-50 cursor-pointer';

  return (
    <div
      role="group"
      aria-label={`${request.title} · ${request.agentLabel} · ${request.shortTag}`}
      data-attention-id={request.id}
      className={`rounded-lg border transition-all duration-150 ${
        isSelected
          ? 'bg-gradient-to-b from-[#2A2213] to-[#1A150B] border-hq-gold-warm shadow-[inset_0_1px_0_rgba(255,200,61,0.16)]'
          : 'bg-[#0F1E2D] border-hq-gunmetal/55 hover:border-hq-muted/70'
      }`}
    >
      <button
        type="button"
        onClick={onSelect}
        aria-label={`Buka sesi ${request.shortTag}: ${request.title}`}
        className="w-full text-left p-2.5 flex items-center justify-between gap-2.5 cursor-pointer"
      >
        <div className="flex items-start gap-2.5 min-w-0">
          <div
            className={`w-8 h-8 rounded-lg border flex items-center justify-center shrink-0 mt-0.5 ${
              isSelected ? 'bg-[#2E2514] border-hq-gold-warm' : 'bg-[#122232] border-hq-gunmetal/70'
            }`}
          >
            {typeMeta.icon}
          </div>

          <div className="min-w-0 space-y-1">
            <div className="flex items-center gap-1.5">
              <span className="text-[12.5px] font-semibold text-hq-platinum truncate">
                {request.agentLabel}
              </span>
              <span className="text-[10.5px] font-mono text-hq-muted shrink-0">{request.shortTag}</span>
            </div>
            <p className="text-[11.5px] text-hq-platinum/85 break-words line-clamp-2">
              {request.description}
            </p>
            <div className="flex flex-wrap items-center gap-1.5 text-[10.5px] text-hq-muted">
              <ExplicitImpactBadge impact={request.impact} />
              <span className="text-hq-platinum/90 font-medium">{typeMeta.label}</span>
              <span aria-hidden="true">·</span>
              <span className="font-mono">{request.timestamp}</span>
              <span aria-hidden="true">·</span>
              <span>{validity(request)}</span>
            </div>
          </div>
        </div>

        <ChevronRight
          className={`w-4 h-4 shrink-0 ${isSelected ? 'text-hq-gold-primary' : 'text-hq-muted'}`}
        />
      </button>

      {onAction && (offered.length > 0 || !request.acknowledged) && (
        <div className="flex flex-wrap gap-1.5 px-2.5 pb-2.5">
          {offered.map((action) => (
            <button
              key={action}
              type="button"
              disabled={busy}
              className={button}
              onClick={oneClick(() => onAction(request.id, action))}
            >
              {ACTION_LABEL[action]}
            </button>
          ))}
          {!request.acknowledged && request.status === 'pending' && (
            <button
              type="button"
              disabled={busy}
              className={button}
              onClick={oneClick(() => onAction(request.id, 'acknowledge'))}
            >
              Sudah saya lihat
            </button>
          )}
        </div>
      )}
    </div>
  );
}

function AttentionRequestList({
  items,
  selectedRequestId,
  onSelectRequest,
  onAction,
  busy,
}: {
  onAction?: (requestId: string, action: AttentionAction) => void;
  busy?: boolean;
  items: AttentionRequest[];
  selectedRequestId: string | null;
  onSelectRequest: (req: AttentionRequest) => void;
}) {
  // An answered request leaves and the next one slides up.
  const unsteady = useUnsteady(items.map((i) => i.id).join(' '));
  if (items.length === 0) {
    return (
      <div className="py-8 px-4 text-center space-y-2">
        <CheckCircle2 className="w-6 h-6 text-hq-green mx-auto" />
        <div className="text-[12.5px] font-medium text-hq-platinum">No unresolved requests</div>
        <p className="text-[11px] text-hq-muted">
          All agent sessions are clear or waiting on external completion.
        </p>
      </div>
    );
  }

  return (
    <div className="space-y-2 max-h-[300px] overflow-y-auto pr-0.5">
      {items.map((req) => (
        <AttentionRequestItem
          key={req.id}
          request={req}
          isSelected={selectedRequestId === req.id}
          onSelect={() => onSelectRequest(req)}
          onAction={onAction}
          busy={busy || unsteady}
        />
      ))}
    </div>
  );
}

function AttentionHistory({
  items,
  onSelectRequest,
}: {
  items: AttentionRequest[];
  onSelectRequest: (req: AttentionRequest) => void;
}) {
  if (items.length === 0) {
    return (
      <div className="py-8 px-4 text-center text-[12px] text-hq-muted">
        No resolved attention requests recorded yet.
      </div>
    );
  }

  return (
    <div className="space-y-2 max-h-[300px] overflow-y-auto pr-0.5">
      {items.map((req) => {
        const typeMeta = getRequestTypeMeta(req.type);
        return (
          <button
            key={req.id}
            type="button"
            onClick={() => onSelectRequest(req)}
            className="w-full text-left p-2.5 rounded-lg bg-[#0F1E2D] border border-hq-gunmetal/55 hover:border-hq-muted/70 transition-colors space-y-1.5 cursor-pointer"
          >
            <div className="flex items-center justify-between gap-2">
              <span className="flex items-center gap-1.5 text-[12px] font-semibold text-hq-platinum truncate">
                {typeMeta.icon}
                <span className="truncate">{req.agentLabel}</span>
              </span>
              <RequestStatusIndicator status={req.status} />
            </div>
            <p className="text-[11.5px] text-hq-muted truncate">{req.description}</p>
            <div className="flex items-center justify-between text-[10.5px] font-mono text-hq-muted/80">
              <span>{typeMeta.label}</span>
              <span>
                {req.resolvedBy ? `${req.resolvedBy} · ` : ''}
                {req.resolvedAt ?? req.timestamp}
              </span>
            </div>
          </button>
        );
      })}
    </div>
  );
}

export function AttentionCenterPopover({
  requests,
  selectedRequestId,
  onSelectRequest,
  onClose,
  onViewAllRequests,
  onAction,
  busy,
  footer,
}: AttentionCenterPopoverProps) {
  const [tab, setTab] = useState<'requests' | 'history'>('requests');

  const unresolved = getUnresolvedRequests(requests);
  const history = requests.filter(
    (r) =>
      r.status === 'approved' ||
      r.status === 'rejected' ||
      r.status === 'changes_requested' ||
      r.status === 'resolved' ||
      r.status === 'expired'
  );

  return (
    <div className="hq-popover-enter fixed inset-x-3 top-16 mx-auto md:mx-0 md:inset-x-auto md:absolute md:left-1/2 md:-translate-x-1/2 md:right-auto md:top-full md:mt-3.5 z-50 w-auto max-w-[356px] md:w-[352px]">
      {/* Vertical Warm-Gold Connector Stem */}
      <div className="pointer-events-none hidden md:flex absolute -top-3.5 left-1/2 -translate-x-1/2 flex-col items-center">
        <span className="w-2.5 h-2.5 rounded-full bg-hq-gold-primary shadow-[0_0_10px_rgba(255,200,61,0.85)] ring-2 ring-hq-deep" />
        <span className="w-[1.5px] h-2.5 bg-hq-gold-warm" />
      </div>

      {/* Floating Attention Center Card with Industrial Corner Brackets */}
      <div className="relative rounded-xl hq-surface-panel backdrop-blur-md border border-hq-gold-warm/85 shadow-[0_24px_56px_rgba(0,0,0,0.84)] overflow-hidden">
        <PrecisionCorners colorClass="border-hq-gold-primary" sizeClass="w-3 h-3" />

        {/* Header */}
        <div className="px-3.5 py-2.5 hq-surface-header border-b border-hq-gunmetal/50 flex items-center justify-between">
          <div className="flex items-center gap-2">
            <div className="w-6 h-6 rounded-md bg-gradient-to-b from-[#2E2514] to-[#1A150B] border border-hq-gold-warm/80 flex items-center justify-center">
              <Shield className="w-3.5 h-3.5 text-hq-gold-primary" />
            </div>
            <span className="font-display text-[13.5px] font-bold text-hq-platinum">
              Attention Center
            </span>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close Attention Center"
            className="p-1 rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel transition-colors cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Segmented Tabs */}
        <div className="px-3.5 pt-2.5">
          <div className="grid grid-cols-2 p-0.5 rounded-lg hq-surface-recessed border border-hq-gunmetal/55">
            <button
              type="button"
              onClick={() => setTab('requests')}
              className={`py-1.5 px-2.5 rounded-md text-[12px] font-semibold flex items-center justify-center gap-1.5 transition-colors cursor-pointer ${
                tab === 'requests'
                  ? 'bg-gradient-to-b from-[#2A2213] to-[#1A150B] text-hq-gold-primary border border-hq-gold-warm/80'
                  : 'text-hq-muted hover:text-hq-platinum border border-transparent'
              }`}
            >
              <span className="font-display">Requests</span>
              <span
                className={`px-1.5 py-0.2 rounded-full text-[10.5px] font-mono font-bold tabular-nums ${
                  tab === 'requests'
                    ? 'bg-hq-gold-primary text-hq-deep'
                    : 'bg-hq-steel text-hq-platinum'
                }`}
              >
                {unresolved.length}
              </span>
            </button>
            <button
              type="button"
              onClick={() => setTab('history')}
              className={`py-1.5 px-2.5 rounded-md text-[12px] font-semibold flex items-center justify-center gap-1.5 transition-colors cursor-pointer ${
                tab === 'history'
                  ? 'bg-gradient-to-b from-[#2A2213] to-[#1A150B] text-hq-gold-primary border border-hq-gold-warm/80'
                  : 'text-hq-muted hover:text-hq-platinum border border-transparent'
              }`}
            >
              <span className="font-display">History</span>
              <span className="text-[10.5px] font-mono text-hq-muted tabular-nums">
                {history.length}
              </span>
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="p-3">
          {tab === 'requests' ? (
            <AttentionRequestList
              items={unresolved}
              selectedRequestId={selectedRequestId}
              onSelectRequest={onSelectRequest}
              onAction={onAction}
              busy={busy}
            />
          ) : (
            <AttentionHistory items={history} onSelectRequest={onSelectRequest} />
          )}
        </div>

        {/* Footer CTA */}
        <div className="px-3 pb-3 pt-0.5">
          <button
            type="button"
            onClick={onViewAllRequests}
            className="w-full py-2 px-3 rounded-lg bg-gradient-to-b from-[#2A2213] to-[#1A150B] hover:from-[#362B17] hover:to-[#241C0F] border border-hq-gold-warm/85 text-hq-gold-primary text-[12px] font-semibold flex items-center justify-center gap-1.5 transition-all active:scale-[0.99] cursor-pointer shadow-[inset_0_1px_0_rgba(255,200,61,0.14)]"
          >
            <span className="font-display">View all requests</span>
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
        </div>
        {footer}
      </div>
    </div>
  );
}
