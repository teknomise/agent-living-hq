// The words of an agent as Markdown. Raw HTML is shown as text (react-markdown's default) and a
// picture is only a link: opening the conversation never fetches anything an answer names.
import { useRef, useState, type ComponentPropsWithoutRef } from 'react';
import { Check, Copy } from 'lucide-react';
import ReactMarkdown, { type Components } from 'react-markdown';
import remarkGfm from 'remark-gfm';

/** The clipboard API needs a secure context; a plain HTTP host copies through a hidden field. */
async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const field = document.createElement('textarea');
    field.value = text;
    field.style.position = 'fixed';
    field.style.opacity = '0';
    document.body.appendChild(field);
    field.select();
    const ok = document.execCommand('copy');
    field.remove();
    return ok;
  }
}

function CodeBlock({ children }: ComponentPropsWithoutRef<'pre'>) {
  const ref = useRef<HTMLPreElement>(null);
  const [copied, setCopied] = useState<'ya' | 'tidak' | null>(null);
  const code = (children as { props?: { className?: string } } | undefined)?.props;
  const language = /language-([\w-]+)/.exec(code?.className ?? '')?.[1];
  const copy = async () => {
    setCopied((await copyText(ref.current?.textContent ?? '')) ? 'ya' : 'tidak');
    window.setTimeout(() => setCopied(null), 2000);
  };
  return (
    <div data-code-block className="rounded-lg hq-surface-recessed border border-hq-gunmetal/65 overflow-hidden my-1.5">
      <div className="pl-3 pr-1.5 py-1 border-b border-hq-gunmetal/45 bg-hq-canvas flex items-center justify-between gap-2">
        <span className="text-[10.5px] font-mono uppercase tracking-wider text-hq-muted">{language ?? 'kode'}</span>
        <button
          type="button"
          onClick={() => void copy()}
          className="inline-flex items-center gap-1 px-2 py-0.5 rounded text-[11px] text-hq-platinum hover:bg-hq-steel cursor-pointer"
        >
          {copied === 'ya' ? <Check className="w-3 h-3 text-hq-green" /> : <Copy className="w-3 h-3" />}
          <span aria-live="polite">{copied === 'ya' ? 'Tersalin' : copied === 'tidak' ? 'Tidak tersalin' : 'Salin'}</span>
        </button>
      </div>
      <pre ref={ref} tabIndex={0} className="p-2.5 overflow-x-auto text-[11.5px] font-mono text-hq-platinum leading-relaxed">
        {children}
      </pre>
    </div>
  );
}

const link = 'text-hq-cyan underline underline-offset-2 break-all';

const COMPONENTS: Components = {
  pre: CodeBlock,
  code: ({ className, children }) =>
    className || String(children).includes('\n') ? (
      <code className={className}>{children}</code>
    ) : (
      <code className="px-1.5 py-0.5 rounded bg-[#07101A] border border-hq-gunmetal/55 text-hq-cyan font-mono text-[11.5px] break-words">
        {children}
      </code>
    ),
  a: ({ href, children }) => (
    <a href={href} target="_blank" rel="noreferrer noopener" className={link}>
      {children}
    </a>
  ),
  img: ({ src, alt }) => (
    <a href={typeof src === 'string' ? src : undefined} target="_blank" rel="noreferrer noopener" className={link}>
      Gambar: {alt || String(src)}
    </a>
  ),
  h1: ({ children }) => <h3 className="font-display text-[15px] font-bold pt-1">{children}</h3>,
  h2: ({ children }) => <h3 className="font-display text-[14px] font-bold pt-1">{children}</h3>,
  h3: ({ children }) => <h4 className="font-display text-[13px] font-bold pt-0.5">{children}</h4>,
  h4: ({ children }) => <h5 className="font-semibold">{children}</h5>,
  ul: ({ children }) => <ul className="list-disc pl-5 space-y-1 marker:text-hq-gold-warm">{children}</ul>,
  ol: ({ children, start }) => (
    <ol start={start} className="list-decimal pl-5 space-y-1 marker:text-hq-gold-warm">
      {children}
    </ol>
  ),
  blockquote: ({ children }) => <blockquote className="border-l-2 border-hq-gold-warm/60 pl-3 text-hq-platinum/85">{children}</blockquote>,
  table: ({ children }) => (
    <div className="overflow-x-auto">
      <table className="text-[12px] border-collapse">{children}</table>
    </div>
  ),
  th: ({ children }) => <th className="border border-hq-gunmetal/65 bg-hq-canvas px-2 py-1 text-left font-semibold">{children}</th>,
  td: ({ children }) => <td className="border border-hq-gunmetal/65 px-2 py-1 align-top">{children}</td>,
  hr: () => <hr className="border-hq-gunmetal/55" />,
};

export function Markdown({ text }: { text: string }) {
  return (
    <div className="space-y-2 text-[13px] leading-relaxed text-hq-platinum break-words">
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={COMPONENTS}>
        {text}
      </ReactMarkdown>
    </div>
  );
}
