// E05 batch 5.3: a view that is loaded on demand may fail to arrive (offline, or a newer build has
// replaced its file). The rest of the app stays, and the user is told.
import { Component, type ReactNode } from 'react';

interface Props {
  what: string;
  children: ReactNode;
}

export class LoadBoundary extends Component<Props, { failed: boolean }> {
  declare readonly props: Props;
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <div role="alert" className="m-auto max-w-sm text-center text-[12.5px] text-hq-platinum space-y-2 px-4">
        <p>{this.props.what} gagal dimuat. Periksa koneksi, lalu muat ulang halaman.</p>
        <button type="button" onClick={() => window.location.reload()} className="px-3 py-1.5 rounded-md border border-hq-gold-warm/70 text-hq-gold-primary hover:bg-hq-steel cursor-pointer">
          Muat ulang
        </button>
      </div>
    );
  }
}
