import {
  Shield,
  MessageSquareMore,
  FileCheck2,
  PauseOctagon,
  AlertCircle,
  HelpCircle,
  CheckCircle2,
  XCircle,
  RotateCcw,
  Clock,
  Loader2,
} from 'lucide-react';
import { AttentionRequestType, RequestLifecycleStatus } from '../types/agentHq';

export function getRequestTypeMeta(type: AttentionRequestType): {
  label: string;
  shortLabel: string;
  icon: React.ReactNode;
} {
  switch (type) {
    case 'permission_required':
      return {
        label: 'Permission required',
        shortLabel: 'Permission required',
        icon: <Shield className="w-4 h-4 text-hq-gold-primary" />,
      };
    case 'user_input_required':
      return {
        label: 'User input required',
        shortLabel: 'Awaiting user input',
        icon: <MessageSquareMore className="w-4 h-4 text-hq-violet" />,
      };
    case 'work_ready_for_review':
      return {
        label: 'Work ready for review',
        shortLabel: 'Ready for work review',
        icon: <FileCheck2 className="w-4 h-4 text-hq-green" />,
      };
    case 'execution_blocked':
      return {
        label: 'Execution blocked',
        shortLabel: 'Execution blocked',
        icon: <PauseOctagon className="w-4 h-4 text-hq-gold-warm" />,
      };
    case 'execution_failed':
      return {
        label: 'Execution failed',
        shortLabel: 'Execution failed',
        icon: <AlertCircle className="w-4 h-4 text-hq-red" />,
      };
    case 'delivery_uncertain':
      return {
        label: 'Delivery uncertain',
        shortLabel: 'Delivery uncertain',
        icon: <HelpCircle className="w-4 h-4 text-hq-muted" />,
      };
  }
}

interface RequestStatusIndicatorProps {
  status: RequestLifecycleStatus;
  customLabel?: string;
}

export function RequestStatusIndicator({ status, customLabel }: RequestStatusIndicatorProps) {
  const map: Record<
    RequestLifecycleStatus,
    { label: string; classes: string; icon: React.ReactNode }
  > = {
    pending: {
      label: customLabel ?? 'Pending',
      classes: 'bg-[#261E10] border-hq-gold-warm/70 text-hq-gold-primary',
      icon: <Clock className="w-3 h-3" />,
    },
    processing: {
      label: customLabel ?? 'Processing',
      classes: 'bg-[#102536] border-hq-cyan/50 text-[#7DD3FC]',
      icon: <Loader2 className="w-3 h-3 animate-spin" />,
    },
    approved: {
      label: customLabel ?? 'Approved',
      classes: 'bg-[#0D251E] border-hq-green/50 text-[#6EE7B7]',
      icon: <CheckCircle2 className="w-3 h-3" />,
    },
    rejected: {
      label: customLabel ?? 'Rejected',
      classes: 'bg-[#2B1318] border-hq-red/50 text-[#FCA5A5]',
      icon: <XCircle className="w-3 h-3" />,
    },
    changes_requested: {
      label: customLabel ?? 'Changes requested',
      classes: 'bg-[#291F10] border-hq-gold-warm/65 text-[#F3CA7A]',
      icon: <RotateCcw className="w-3 h-3" />,
    },
    resolved: {
      label: customLabel ?? 'Resolved',
      classes: 'bg-[#0D251E] border-hq-green/45 text-[#6EE7B7]',
      icon: <CheckCircle2 className="w-3 h-3" />,
    },
    expired: {
      label: customLabel ?? 'Expired',
      classes: 'bg-hq-steel/70 border-hq-gunmetal text-hq-muted',
      icon: <Clock className="w-3 h-3" />,
    },
    failed: {
      label: customLabel ?? 'Failed',
      classes: 'bg-[#2B1318] border-hq-red/50 text-[#FCA5A5]',
      icon: <AlertCircle className="w-3 h-3" />,
    },
    unknown: {
      label: customLabel ?? 'Unknown',
      classes: 'bg-hq-steel/70 border-hq-gunmetal text-hq-muted',
      icon: <HelpCircle className="w-3 h-3" />,
    },
  };

  const cfg = map[status];

  return (
    <span
      className={`inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full border text-[11px] font-medium whitespace-nowrap shrink-0 ${cfg.classes}`}
    >
      {cfg.icon}
      <span>{cfg.label}</span>
    </span>
  );
}

export function ExplicitImpactBadge({ impact }: { impact?: 'Low' | 'Medium' | 'High' }) {
  if (!impact) return null;
  const tone =
    impact === 'High'
      ? 'bg-[#2B1318] border-hq-red/50 text-[#FCA5A5]'
      : impact === 'Medium'
      ? 'bg-[#261E10] border-hq-gold-warm/75 text-hq-gold-primary'
      : 'bg-[#0D251E] border-hq-green/45 text-[#6EE7B7]';
  const activeBars = impact === 'High' ? 3 : impact === 'Medium' ? 2 : 1;

  return (
    <span
      className={`inline-flex items-center gap-1.5 px-1.5 py-0.5 rounded border text-[10.5px] font-semibold ${tone}`}
    >
      <span className="inline-flex items-end gap-[1.5px] h-2.5" aria-hidden="true">
        {[1, 2, 3].map((bar) => (
          <span
            key={bar}
            className={`w-[2px] rounded-xs ${
              bar === 1 ? 'h-1.5' : bar === 2 ? 'h-2' : 'h-2.5'
            } ${bar <= activeBars ? 'bg-current' : 'bg-current opacity-30'}`}
          />
        ))}
      </span>
      <span>{impact}</span>
    </span>
  );
}
