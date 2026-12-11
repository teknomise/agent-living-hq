import { useState } from 'react';
import {
  Shield,
  Check,
  X,
  MessageSquareMore,
  FileCheck2,
  CheckCircle2,
  AlertTriangle,
  RotateCcw,
  Send,
  History,
  PauseOctagon,
} from 'lucide-react';
import {
  AttentionRequest,
  RequestLifecycleStatus,
  WorkItem,
} from '../types/agentHq';
import { ExplicitImpactBadge, RequestStatusIndicator } from './RequestStatusIndicator';
import { isUnresolvedStatus } from '../lib/attention';
import { getWorkReviewBlockReason } from '../lib/workspace';

/* ==================== A. INLINE PERMISSION REQUEST ==================== */
const PERMISSION_RESOLUTION_LABELS: Record<RequestLifecycleStatus, string> = {
  pending: 'Pending',
  processing: 'Processing',
  approved: 'Approved',
  rejected: 'Rejected',
  changes_requested: 'Changes requested',
  resolved: 'Resolved',
  expired: 'Expired',
  failed: 'Failed',
  unknown: 'Unknown',
};

function renderPermissionResolutionLabel(status: RequestLifecycleStatus): string {
  return PERMISSION_RESOLUTION_LABELS[status] ?? 'Closed';
}

interface InlinePermissionRequestProps {
  request: AttentionRequest;
  highlighted?: boolean;
  onDecision: (requestId: string, decision: 'approved' | 'rejected') => void;
}

export function InlinePermissionRequest({
  request,
  highlighted,
  onDecision,
}: InlinePermissionRequestProps) {
  const isPending = request.status === 'pending' || request.status === 'failed';
  const isProcessing = request.status === 'processing';

  return (
    <div
      id={`timeline-req-${request.id}`}
      className={`rounded-xl border p-3.5 space-y-3 transition-all ${
        highlighted
          ? 'bg-gradient-to-b from-[#2A2213] to-[#1A150B] border-hq-gold-primary shadow-[0_0_24px_rgba(255,200,61,0.18)]'
          : request.status === 'pending' || request.status === 'processing'
          ? 'bg-gradient-to-b from-[#241D10] to-[#171209] border-hq-gold-warm/85 shadow-[inset_0_1px_0_rgba(255,200,61,0.1)]'
          : 'bg-[#0F1E2D] border-hq-gunmetal/60'
      }`}
    >
      {/* Header */}
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <div className="w-6 h-6 rounded-md bg-gradient-to-b from-[#2E2514] to-[#1A150B] border border-hq-gold-warm/80 flex items-center justify-center shrink-0">
            <Shield className="w-3.5 h-3.5 text-hq-gold-primary" />
          </div>
          <span className="font-display text-[13px] font-semibold text-hq-platinum truncate">
            {request.title}
          </span>
        </div>
        <RequestStatusIndicator
          status={request.status}
          customLabel={request.status === 'pending' ? 'Waiting for permission' : undefined}
        />
      </div>

      {/* Metadata Grid */}
      <div className="space-y-2 text-[12px]">
        <div className="grid grid-cols-[84px_1fr] items-center gap-2">
          <span className="text-hq-muted">Action</span>
          <div className="px-2.5 py-1 rounded-md hq-surface-recessed border border-hq-gunmetal/70 text-hq-platinum font-semibold truncate">
            {request.actionLabel ?? request.description}
          </div>
        </div>

        {request.environment && (
          <div className="grid grid-cols-[84px_1fr] items-center gap-2">
            <span className="text-hq-muted">Environment</span>
            <span className="text-hq-platinum font-mono text-[11.5px]">{request.environment}</span>
          </div>
        )}

        {request.reason && (
          <div className="grid grid-cols-[84px_1fr] items-start gap-2">
            <span className="text-hq-muted">Reason</span>
            <p className="text-hq-platinum/90 leading-relaxed">{request.reason}</p>
          </div>
        )}

        {request.impact && (
          <div className="grid grid-cols-[84px_1fr] items-center gap-2">
            <span className="text-hq-muted">Impact</span>
            <div>
              <ExplicitImpactBadge impact={request.impact} />
            </div>
          </div>
        )}

        <div className="grid grid-cols-[84px_1fr] items-center gap-2 text-[11px] text-hq-muted">
          <span>Session</span>
          <span className="font-mono text-hq-platinum/85 truncate">
            {request.agentLabel} · {request.timestamp}
          </span>
        </div>
      </div>

      {request.errorMessage && (
        <div className="px-2.5 py-2 rounded-md bg-[#261216] border border-hq-red/45 text-[11.5px] text-[#FECACA] flex items-center gap-2">
          <AlertTriangle className="w-3.5 h-3.5 shrink-0 text-hq-red" />
          <span>{request.errorMessage}</span>
        </div>
      )}

      {/* Actions */}
      {isPending || isProcessing ? (
        <div className="grid grid-cols-2 gap-2 pt-1">
          <button
            type="button"
            disabled={isProcessing}
            onClick={() => onDecision(request.id, 'rejected')}
            className="py-2 px-3 rounded-lg bg-[#122232] hover:bg-hq-steel disabled:opacity-50 border border-hq-gunmetal/75 text-hq-platinum text-[12px] font-semibold flex items-center justify-center gap-1.5 transition-all active:scale-[0.98] cursor-pointer"
          >
            <X className="w-3.5 h-3.5" />
            <span>Reject</span>
          </button>
          <button
            type="button"
            disabled={isProcessing}
            onClick={() => onDecision(request.id, 'approved')}
            className="py-2 px-3 rounded-lg bg-gradient-to-b from-[#4F3B18] to-[#2E220D] hover:from-[#5F471E] hover:to-[#392B11] disabled:opacity-50 border border-hq-gold-primary text-[#FFE394] text-[12px] font-bold flex items-center justify-center gap-1.5 transition-all active:scale-[0.98] cursor-pointer shadow-[0_0_16px_rgba(255,200,61,0.18)]"
          >
            <Check className="w-3.5 h-3.5 stroke-[2.5] text-hq-gold-primary" />
            <span>
              {isProcessing
                ? 'Processing...'
                : request.status === 'failed'
                ? 'Retry Approve'
                : 'Approve'}
            </span>
          </button>
        </div>
      ) : (
        <div className="pt-1.5 text-[11px] font-mono text-hq-muted flex items-center justify-between border-t border-hq-gunmetal/40">
          <span>
            {renderPermissionResolutionLabel(request.status)} by{' '}
            {request.resolvedBy ?? 'risdyanto'}
          </span>
          <span>{request.resolvedAt ?? 'Just now'}</span>
        </div>
      )}
    </div>
  );
}

/* ==================== B. INLINE USER INPUT REQUEST ==================== */
interface InlineUserInputRequestProps {
  request: AttentionRequest;
  highlighted?: boolean;
  onReply: (requestId: string, replyText: string) => void;
}

export function InlineUserInputRequest({
  request,
  highlighted,
  onReply,
}: InlineUserInputRequestProps) {
  const [replyDraft, setReplyDraft] = useState('');
  const isResolved = !isUnresolvedStatus(request.status);

  const submitReply = (text: string) => {
    const clean = text.trim();
    if (!clean || isResolved) return;
    onReply(request.id, clean);
    setReplyDraft('');
  };

  return (
    <div
      id={`timeline-req-${request.id}`}
      className={`rounded-xl border p-3.5 space-y-2.5 transition-all ${
        highlighted
          ? 'bg-gradient-to-b from-[#211938] to-[#141024] border-hq-violet shadow-[0_0_20px_rgba(167,139,250,0.18)]'
          : isResolved
          ? 'bg-[#0F1E2D] border-hq-gunmetal/55'
          : 'bg-gradient-to-b from-[#1B1530] to-[#121022] border-hq-violet/60'
      }`}
    >
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <div className="w-6 h-6 rounded-md bg-[#241B40] border border-hq-violet/60 flex items-center justify-center shrink-0">
            <MessageSquareMore className="w-3.5 h-3.5 text-hq-violet" />
          </div>
          <span className="font-display text-[12.5px] font-semibold text-hq-platinum truncate">
            {request.agentLabel} · User input required
          </span>
        </div>
        <RequestStatusIndicator
          status={request.status}
          customLabel={request.status === 'pending' ? 'Awaiting input' : undefined}
        />
      </div>

      <p className="text-[12.5px] text-hq-platinum leading-relaxed">
        {request.question ?? request.description}
      </p>

      {!isResolved ? (
        <div className="space-y-2">
          {request.choices && request.choices.length > 0 && (
            <div className="flex flex-wrap gap-1.5">
              {request.choices.map((choice) => (
                <button
                  key={choice}
                  type="button"
                  onClick={() => submitReply(choice)}
                  className="px-2.5 py-1 rounded-md bg-[#231B3B] hover:bg-[#2F244F] border border-hq-violet/45 hover:border-hq-violet text-[11.5px] font-medium text-[#DDD6FE] transition-colors cursor-pointer"
                >
                  {choice}
                </button>
              ))}
            </div>
          )}

          <div className="flex flex-wrap items-center gap-1.5">
            <input
              type="text"
              value={replyDraft}
              onChange={(e) => setReplyDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') {
                  e.preventDefault();
                  submitReply(replyDraft);
                }
              }}
              placeholder="Reply to this question..."
              className="min-w-0 flex-1 basis-[120px] px-2.5 py-1.5 rounded-md hq-surface-recessed border border-hq-gunmetal/70 text-[12px] text-hq-platinum placeholder:text-hq-muted/65 focus:outline-none focus:border-hq-violet"
            />
            <button
              type="button"
              onClick={() => submitReply(replyDraft)}
              className="shrink-0 px-3 py-1.5 rounded-md bg-hq-violet/20 hover:bg-hq-violet/30 border border-hq-violet/65 text-[#DDD6FE] text-[11.5px] font-semibold flex items-center gap-1 cursor-pointer transition-colors"
            >
              <Send className="w-3 h-3" />
              <span>Reply</span>
            </button>
          </div>
        </div>
      ) : (
        <div className="px-2.5 py-1.5 rounded-md hq-surface-recessed border border-hq-gunmetal/55 text-[11.5px] text-hq-platinum">
          <span className="text-hq-muted">Your reply:</span> {request.userReply}
        </div>
      )}
    </div>
  );
}

/* ==================== C. INLINE BLOCKED EXECUTION ==================== */
const BLOCKED_RESOLUTION_LABELS: Record<RequestLifecycleStatus, string> = {
  pending: 'Pending',
  processing: 'Processing',
  approved: 'Approved',
  rejected: 'Rejected',
  changes_requested: 'Changes requested',
  resolved: 'Resolved',
  expired: 'Expired',
  failed: 'Failed',
  unknown: 'Unknown',
};

function renderBlockedResolutionLabel(status: RequestLifecycleStatus): string {
  return BLOCKED_RESOLUTION_LABELS[status] ?? 'Closed';
}

interface InlineBlockedExecutionProps {
  request: AttentionRequest;
  highlighted?: boolean;
  onResolve: (requestId: string, action: 'retry' | 'dismiss') => void;
}

export function InlineBlockedExecution({
  request,
  highlighted,
  onResolve,
}: InlineBlockedExecutionProps) {
  const isPending = request.status === 'pending' || request.status === 'failed';
  const isProcessing = request.status === 'processing';

  return (
    <div
      id={`timeline-req-${request.id}`}
      className={`rounded-xl border p-3.5 space-y-3 transition-all ${
        highlighted
          ? 'bg-gradient-to-b from-[#2A2213] to-[#1A150B] border-hq-gold-primary shadow-[0_0_24px_rgba(255,200,61,0.18)]'
          : isPending || isProcessing
          ? 'bg-gradient-to-b from-[#241D10] to-[#171209] border-hq-gold-warm/85 shadow-[inset_0_1px_0_rgba(255,200,61,0.1)]'
          : 'bg-[#0F1E2D] border-hq-gunmetal/55'
      }`}
    >
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <div className="w-6 h-6 rounded-md bg-gradient-to-b from-[#2E2514] to-[#1A150B] border border-hq-gold-warm/80 flex items-center justify-center shrink-0">
            <PauseOctagon className="w-3.5 h-3.5 text-hq-gold-primary" />
          </div>
          <span className="font-display text-[13px] font-semibold text-hq-platinum truncate">
            Execution blocked
          </span>
        </div>
        <RequestStatusIndicator
          status={request.status}
          customLabel={
            request.status === 'pending' || request.status === 'failed'
              ? 'Blocked · action required'
              : undefined
          }
        />
      </div>

      <p className="text-[12.5px] text-hq-platinum leading-relaxed">{request.description}</p>

      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] font-mono text-hq-muted">
        <span>{request.agentLabel}</span>
        <span>Reported {request.timestamp}</span>
        {request.impact && (
          <span className="flex items-center gap-1.5">
            Impact <ExplicitImpactBadge impact={request.impact} />
          </span>
        )}
      </div>

      {isPending || isProcessing ? (
        <div className="grid grid-cols-2 gap-2 pt-1">
          <button
            type="button"
            disabled={isProcessing}
            onClick={() => onResolve(request.id, 'dismiss')}
            className="py-2 px-3 rounded-lg bg-[#122232] hover:bg-hq-steel disabled:opacity-50 border border-hq-gunmetal/75 text-hq-platinum text-[12px] font-semibold flex items-center justify-center gap-1.5 transition-all active:scale-[0.98] cursor-pointer"
          >
            <X className="w-3.5 h-3.5" />
            <span>Dismiss</span>
          </button>
          <button
            type="button"
            disabled={isProcessing}
            onClick={() => onResolve(request.id, 'retry')}
            className="py-2 px-3 rounded-lg bg-gradient-to-b from-[#4F3B18] to-[#2E220D] hover:from-[#5F471E] hover:to-[#392B11] disabled:opacity-50 border border-hq-gold-primary text-[#FFE394] text-[12px] font-bold flex items-center justify-center gap-1.5 transition-all active:scale-[0.98] cursor-pointer shadow-[0_0_16px_rgba(255,200,61,0.18)]"
          >
            <RotateCcw className="w-3.5 h-3.5" />
            <span>{isProcessing ? 'Retrying...' : 'Retry'}</span>
          </button>
        </div>
      ) : (
        <div className="pt-1.5 text-[11px] font-mono text-hq-muted flex items-center justify-between gap-2 border-t border-hq-gunmetal/40">
          <span className="truncate">
            {renderBlockedResolutionLabel(request.status)} by {request.resolvedBy ?? 'risdyanto'}
            {request.resolutionNote ? ` · ${request.resolutionNote}` : ''}
          </span>
          <span className="shrink-0">{request.resolvedAt ?? 'Just now'}</span>
        </div>
      )}
    </div>
  );
}

/* ==================== D. INLINE WORK APPROVAL ==================== */
interface InlineWorkApprovalProps {
  workItem: WorkItem;
  currentUsername: string;
  highlighted?: boolean;
  onViewEvidence: (workItemId: string) => void;
  onReviewDecision: (
    workItemId: string,
    decision: 'approved' | 'rejected' | 'changes_requested',
    note?: string
  ) => void;
}

export function InlineWorkApproval({
  workItem,
  currentUsername,
  highlighted,
  onViewEvidence,
  onReviewDecision,
}: InlineWorkApprovalProps) {
  const [changeNote, setChangeNote] = useState('');
  const [showChangeBox, setShowChangeBox] = useState(false);

  const approvalBlockedReason = getWorkReviewBlockReason(workItem, currentUsername);

  const isPending = workItem.reviewStatus === 'pending';

  return (
    <div
      id={`timeline-work-${workItem.id}`}
      className={`rounded-xl border p-3.5 space-y-3 transition-all ${
        highlighted
          ? 'bg-[#122436] border-hq-gold-primary shadow-[0_0_20px_rgba(255,200,61,0.16)]'
          : 'bg-[#0F1E2D] border-hq-gunmetal/75'
      }`}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-start gap-2 min-w-0">
          <div className="w-6 h-6 rounded-md bg-[#0D221A] border border-hq-green/50 flex items-center justify-center shrink-0 mt-0.5">
            <FileCheck2 className="w-3.5 h-3.5 text-hq-green" />
          </div>
          <div className="min-w-0">
            <div className="font-display text-[12.5px] font-semibold text-hq-platinum leading-snug">
              {workItem.title}
            </div>
            <div className="text-[11px] font-mono text-hq-muted mt-0.5">
              {workItem.id} · {workItem.revision} · Reviewer: {workItem.assignedReviewer}
            </div>
          </div>
        </div>
        <RequestStatusIndicator
          status={workItem.reviewStatus}
          customLabel={workItem.reviewStatus === 'pending' ? 'Ready for review' : undefined}
        />
      </div>

      {/* Acceptance Criteria Checklist */}
      <div className="rounded-lg hq-surface-recessed border border-hq-gunmetal/55 p-2.5 space-y-1.5">
        <div className="font-display text-[10.5px] font-semibold uppercase tracking-wider text-hq-muted">
          Acceptance Criteria
        </div>
        {workItem.acceptanceCriteria.map((c) => (
          <div key={c.id} className="flex items-start gap-2 text-[11.5px]">
            {c.verified ? (
              <CheckCircle2 className="w-3.5 h-3.5 text-hq-green shrink-0 mt-0.5" />
            ) : (
              <AlertTriangle className="w-3.5 h-3.5 text-hq-gold-primary shrink-0 mt-0.5" />
            )}
            <span className={c.verified ? 'text-hq-platinum/90' : 'text-[#FFE394] font-medium'}>
              {c.label}
            </span>
          </div>
        ))}
      </div>

      {/* Evidence & Test Summary */}
      <div className="flex flex-wrap items-center justify-between gap-2 text-[11.5px] px-2.5 py-2 rounded-lg bg-[#0B1622] border border-hq-gunmetal/55">
        <div className="space-y-0.5">
          <div className="text-hq-platinum">{workItem.evidenceSummary}</div>
          {workItem.testSummary && (
            <div className="font-mono text-[11px] text-hq-green">{workItem.testSummary}</div>
          )}
        </div>
        <button
          type="button"
          onClick={() => onViewEvidence(workItem.id)}
          className="px-2.5 py-1 rounded-md bg-hq-steel hover:bg-hq-elevated border border-hq-gunmetal/75 text-[11px] font-semibold text-hq-platinum shrink-0 cursor-pointer transition-colors"
        >
          View evidence
        </button>
      </div>

      {/* Safeguard Banner */}
      {isPending && approvalBlockedReason && (
        <div className="px-2.5 py-2 rounded-md bg-[#2A2213] border border-hq-gold-warm/70 text-[11.5px] text-[#FFE394] flex items-center gap-2">
          <AlertTriangle className="w-3.5 h-3.5 text-hq-gold-primary shrink-0" />
          <span>Approval disabled: {approvalBlockedReason}.</span>
        </div>
      )}

      {showChangeBox && isPending && (
        <div className="space-y-1.5">
          <input
            type="text"
            value={changeNote}
            onChange={(e) => setChangeNote(e.target.value)}
            placeholder="Describe required changes..."
            className="w-full px-2.5 py-1.5 rounded-md hq-surface-recessed border border-hq-gunmetal/70 text-[12px] text-hq-platinum placeholder:text-hq-muted/65 focus:outline-none focus:border-hq-gold-primary"
          />
          <div className="flex justify-end gap-1.5">
            <button
              type="button"
              onClick={() => setShowChangeBox(false)}
              className="px-2.5 py-1 rounded text-[11px] text-hq-muted hover:text-hq-platinum cursor-pointer"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={() => {
                onReviewDecision(
                  workItem.id,
                  'changes_requested',
                  changeNote.trim() || 'Requested verification updates'
                );
                setShowChangeBox(false);
              }}
              className="px-2.5 py-1 rounded bg-hq-gold-primary/20 border border-hq-gold-warm/70 text-[#FFE394] text-[11px] font-semibold cursor-pointer"
            >
              Submit changes request
            </button>
          </div>
        </div>
      )}

      {/* Review Actions */}
      {isPending ? (
        <div className="flex flex-wrap gap-1.5 pt-0.5">
          <button
            type="button"
            onClick={() => setShowChangeBox((s) => !s)}
            className="flex-1 basis-[96px] min-w-0 py-1.5 px-2 rounded-lg bg-[#122232] hover:bg-hq-steel border border-hq-gunmetal/70 text-hq-platinum text-[11.5px] font-medium flex items-center justify-center gap-1 cursor-pointer transition-colors"
          >
            <RotateCcw className="w-3 h-3" />
            <span>Request changes</span>
          </button>
          <button
            type="button"
            onClick={() => onReviewDecision(workItem.id, 'rejected')}
            className="flex-1 basis-[72px] min-w-0 py-1.5 px-2 rounded-lg bg-[#122232] hover:bg-[#261216] border border-hq-gunmetal/70 hover:border-hq-red/60 text-hq-platinum text-[11.5px] font-medium flex items-center justify-center gap-1 cursor-pointer transition-colors"
          >
            <X className="w-3 h-3" />
            <span>Reject</span>
          </button>
          <button
            type="button"
            disabled={Boolean(approvalBlockedReason)}
            title={approvalBlockedReason ?? 'Approve WorkItem'}
            onClick={() => onReviewDecision(workItem.id, 'approved')}
            className="flex-1 basis-[72px] min-w-0 py-1.5 px-2 rounded-lg bg-hq-gold-primary hover:bg-[#FFD466] disabled:bg-hq-steel disabled:text-hq-muted/70 disabled:border-hq-gunmetal/50 border border-[#FFE394]/60 text-hq-deep text-[11.5px] font-bold flex items-center justify-center gap-1 transition-colors cursor-pointer disabled:cursor-not-allowed"
          >
            <Check className="w-3 h-3" />
            <span>Approve</span>
          </button>
        </div>
      ) : (
        <div className="pt-1.5 text-[11px] font-mono text-hq-muted flex items-center justify-between border-t border-hq-gunmetal/40">
          <span>
            Decision by {workItem.reviewedBy ?? currentUsername}
            {workItem.reviewNote ? ` · ${workItem.reviewNote}` : ''}
          </span>
          <span>{workItem.reviewedAt ?? 'Just now'}</span>
        </div>
      )}
    </div>
  );
}

/* ==================== E. REQUEST RESOLUTION RECORD ==================== */
interface RequestResolutionRecordProps {
  requestTitle: string;
  decision: RequestLifecycleStatus;
  actor: string;
  timestamp: string;
  note?: string;
}

export function RequestResolutionRecord({
  requestTitle,
  decision,
  actor,
  timestamp,
  note,
}: RequestResolutionRecordProps) {
  return (
    <div className="px-3 py-2 rounded-lg hq-surface-recessed border border-hq-gunmetal/50 flex items-center justify-between gap-2 text-[11.5px]">
      <div className="flex items-center gap-2 min-w-0">
        <History className="w-3.5 h-3.5 text-hq-muted shrink-0" />
        <span className="text-hq-platinum/85 truncate">
          <span className="font-medium text-hq-platinum">{requestTitle}</span> · {actor}
          {note ? ` — "${note}"` : ''}
        </span>
      </div>
      <div className="flex items-center gap-2 shrink-0">
        <RequestStatusIndicator status={decision} />
        <span className="font-mono text-[10.5px] text-hq-muted">{timestamp}</span>
      </div>
    </div>
  );
}
