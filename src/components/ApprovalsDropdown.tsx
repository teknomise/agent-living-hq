import { useState } from 'react';
import { CheckSquare, AlertTriangle, ChevronRight, X } from 'lucide-react';
import { WorkItem } from '../types/agentHq';
import { RequestStatusIndicator } from './RequestStatusIndicator';
import { PrecisionCorners } from './ui/IndustrialPrimitives';
import { getPendingWorkReviews, getReviewedWorkItems } from '../lib/attention';
import { getWorkReviewBlockReason } from '../lib/workspace';

interface ApprovalsDropdownProps {
  /** Formal reviews are not built yet. */
  unavailable?: boolean;
  workItems: WorkItem[];
  currentUsername: string;
  isOpen: boolean;
  onToggle: () => void;
  onClose: () => void;
  onSelectWorkItem: (workItem: WorkItem) => void;
}

type ApprovalFilter = 'pending' | 'history' | 'approved' | 'rejected' | 'changes_requested';

export function ApprovalsDropdown({
  workItems,
  unavailable,
  currentUsername,
  isOpen,
  onToggle,
  onClose,
  onSelectWorkItem,
}: ApprovalsDropdownProps) {
  const [filter, setFilter] = useState<ApprovalFilter>('pending');

  const pendingReviews = getPendingWorkReviews(workItems);
  const historyReviews = getReviewedWorkItems(workItems);

  const filteredItems = workItems.filter((w) => {
    if (filter === 'pending') return w.reviewStatus === 'pending';
    if (filter === 'history') return w.reviewStatus !== 'pending';
    return w.reviewStatus === filter;
  });

  return (
    <div className="relative">
      <button
        type="button"
        onClick={onToggle}
        aria-expanded={isOpen}
        aria-label={unavailable ? 'Approvals (belum tersedia)' : `Approvals (${pendingReviews.length} pending formal WorkItem reviews)`}
        title={unavailable ? 'Persetujuan formal WorkItem belum dibuat di Agent HQ. Izin runtime ada di Needs You.' : `Formal WorkItem engineering reviews (${pendingReviews.length} pending, excludes runtime permission requests)`}
        className={`flex items-center gap-1.5 px-2 min-[1360px]:px-2.5 h-9 rounded-lg text-[12.5px] font-medium transition-all duration-150 whitespace-nowrap shrink-0 cursor-pointer border active:scale-[0.98] ${
          isOpen
            ? 'bg-hq-elevated border-hq-muted/75 text-hq-platinum shadow-[inset_0_1px_0_rgba(213,223,229,0.12)]'
            : 'bg-hq-canvas/90 hover:bg-hq-steel border-hq-gunmetal/65 hover:border-hq-muted/70 text-hq-platinum'
        }`}
      >
        <CheckSquare className={`w-4 h-4 shrink-0 ${pendingReviews.length > 0 ? 'text-hq-gold-warm' : 'text-hq-muted'}`} />
        <span className={unavailable ? 'hidden min-[1440px]:inline' : 'hidden min-[1160px]:inline'}>Approvals</span>
        <span
          className={`font-mono text-[12px] font-semibold tabular-nums ${
            pendingReviews.length > 0 ? 'text-hq-gold-warm' : 'text-hq-muted'
          }`}
        >
          {unavailable ? '—' : pendingReviews.length}
        </span>
      </button>

      {isOpen && (
        <div className="hq-popover-enter absolute right-0 mt-2.5 w-[364px] max-w-[calc(100vw-1rem)] rounded-xl hq-surface-panel backdrop-blur-md border border-hq-gunmetal/85 shadow-[0_24px_56px_rgba(0,0,0,0.84)] z-50 overflow-hidden">
          <PrecisionCorners colorClass="border-hq-gold-warm/85" sizeClass="w-2.5 h-2.5" />

          <div className="px-3.5 py-2.5 hq-surface-header border-b border-hq-gunmetal/50 flex items-center justify-between">
            <div>
              <div className="font-display text-[13px] font-bold text-hq-platinum">
                WorkItem Approvals
              </div>
              <div className="text-[11px] text-hq-muted">
                {unavailable
                  ? 'Belum tersedia. Izin runtime ada di Needs You.'
                  : `Formal engineering reviews (${pendingReviews.length} pending)`}
              </div>
            </div>
            <button
              type="button"
              onClick={onClose}
              aria-label="Close approvals menu"
              className="p-1 rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel cursor-pointer"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          {/* Filter Strip */}
          <div className="px-3 pt-2.5 flex items-center gap-1 overflow-x-auto">
            {(
              [
                ['pending', `Pending (${pendingReviews.length})`],
                ['history', `History (${historyReviews.length})`],
                ['approved', 'Approved'],
                ['changes_requested', 'Changes'],
                ['rejected', 'Rejected'],
              ] as [ApprovalFilter, string][]
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                onClick={() => setFilter(key)}
                className={`px-2 py-1 rounded-md text-[11px] font-medium whitespace-nowrap cursor-pointer border transition-colors ${
                  filter === key
                    ? 'bg-gradient-to-b from-[#2A2213] to-[#1A150B] border-hq-gold-warm/80 text-hq-gold-primary'
                    : 'bg-[#0F1E2D] border-transparent text-hq-muted hover:text-hq-platinum'
                }`}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="p-3 space-y-2 max-h-72 overflow-y-auto">
            {filteredItems.length === 0 ? (
              <div className="py-6 text-center text-[12px] text-hq-muted">
                No WorkItem reviews in this view.
              </div>
            ) : (
              filteredItems.map((wi) => {
                const approvalBlockedReason =
                  wi.reviewStatus === 'pending'
                    ? getWorkReviewBlockReason(wi, currentUsername)
                    : null;
                return (
                  <button
                    key={wi.id}
                    type="button"
                    onClick={() => {
                      onSelectWorkItem(wi);
                      onClose();
                    }}
                    className="w-full text-left p-2.5 rounded-lg bg-[#0F1E2D] hover:bg-[#16293B] border border-hq-gunmetal/60 hover:border-hq-muted/70 transition-colors space-y-1.5 cursor-pointer"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-[11px] font-mono text-hq-gold-primary">
                        {wi.id} · {wi.revision}
                      </span>
                      <RequestStatusIndicator
                        status={wi.reviewStatus}
                        customLabel={
                          wi.reviewStatus === 'pending' ? 'Ready for review' : undefined
                        }
                      />
                    </div>
                    <div className="text-[12.5px] font-semibold text-hq-platinum leading-snug">
                      {wi.title}
                    </div>
                    <div className="flex items-center justify-between text-[11px] text-hq-muted">
                      <span>Reviewer: {wi.assignedReviewer}</span>
                      <ChevronRight className="w-3.5 h-3.5" />
                    </div>
                    {approvalBlockedReason && (
                      <div className="flex items-center gap-1.5 text-[11px] text-hq-gold-primary pt-0.5">
                        <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                        <span>Approval blocked: {approvalBlockedReason}</span>
                      </div>
                    )}
                  </button>
                );
              })
            )}
          </div>
        </div>
      )}
    </div>
  );
}
