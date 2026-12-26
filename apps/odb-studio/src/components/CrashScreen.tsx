import { Component, type ReactNode } from "react";

/** Shown instead of a blank window if the interface itself fails. With `page`, only that page is replaced. */
export class CrashScreen extends Component<{ children: ReactNode; page?: boolean }, { error: Error | null }> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    if (this.props.page) {
      return (
        <section className="panel" role="alert">
          <h2>This page stopped working</h2>
          <p>The rest of Studio is unaffected, and anything that was running carries on.</p>
          <button className="btn primary" onClick={() => this.setState({ error: null })}>
            Open it again
          </button>
          <pre>{error.stack ?? error.message}</pre>
        </section>
      );
    }
    return (
      <main className="crash" role="alert">
        <h1>Studio's window stopped working</h1>
        <p>
          If a drive was being written to, that carries on in the background. Wait until the drive's light stops blinking
          before you reload or unplug it.
        </p>
        <button className="btn primary" onClick={() => location.reload()}>
          Reload window
        </button>
        <pre>{error.stack ?? error.message}</pre>
      </main>
    );
  }
}
