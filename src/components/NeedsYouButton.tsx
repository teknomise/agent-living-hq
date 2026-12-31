import { Bell } from 'lucide-react';

interface NeedsYouButtonProps {
  unresolvedCount: number;
  isOpen: boolean;
  onClick: () => void;
}

export function NeedsYouButton({ unresolvedCount, isOpen, onClick }: NeedsYouButtonProps) {
  const hasUnresolved = unresolvedCount > 0;

  return (
    <button
      type="button"
      onClick={onClick}
      aria-expanded={isOpen}
      aria-label={`Needs you ${unresolvedCount}, unresolved`}
      title={`Attention requests requiring operator action (${unresolvedCount} unresolved)`}
      className={`relative flex items-center gap-1 sm:gap-1.5 px-2 min-[1800px]:px-3 h-9 rounded-lg text-[12.5px] font-semibold transition-all duration-150 whitespace-nowrap shrink-0 cursor-pointer border active:scale-[0.98] ${
        hasUnresolved
          ? isOpen
            ? 'bg-gradient-to-b from-[#3A2D15] to-[#241B0D] border-hq-gold-primary text-[#FFE394] shadow-[inset_0_1px_0_rgba(255,200,61,0.22),0_0_16px_rgba(216,181,107,0.18)]'
            : 'bg-gradient-to-b from-[#2E2311] to-[#1D160B] border-hq-gold-warm/85 text-[#F6D381] hover:border-hq-gold-primary shadow-[inset_0_1px_0_rgba(255,200,61,0.12)]'
          : isOpen
          ? 'bg-hq-elevated border-hq-muted/75 text-hq-platinum'
          : 'bg-hq-canvas/90 border-hq-gunmetal/65 text-hq-muted hover:text-hq-platinum hover:border-hq-muted/70'
      }`}
    >
      <Bell className={`w-4 h-4 shrink-0 ${hasUnresolved ? 'text-hq-gold-primary' : 'text-hq-muted'}`} />
      <span className="font-display hidden sm:inline">Needs you</span>
      {' '}
      <span
        className={`inline-flex items-center justify-center min-w-[18px] h-[18px] px-1 rounded-md text-[11px] font-mono font-bold tabular-nums ${
          hasUnresolved
            ? 'bg-[#D9483B] text-white shadow-sm'
            : 'bg-hq-steel text-hq-muted'
        }`}
      >
        {unresolvedCount}
      </span>
    </button>
  );
}
