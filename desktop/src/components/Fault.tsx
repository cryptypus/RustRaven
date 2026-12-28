import { Component, type ReactNode } from "react";

interface FaultProps {
  children: ReactNode;
}

/** Keeps a fault in one page from taking down the whole window. */
export class Fault extends Component<FaultProps, { message: string | undefined }> {
  override state: { message: string | undefined } = { message: undefined };

  static getDerivedStateFromError(error: unknown) {
    return { message: error instanceof Error ? error.message : String(error) };
  }

  override render() {
    const { message } = this.state;
    if (message === undefined) return this.props.children;
    return (
      <div role="alert" className="space-y-3 p-7">
        <p>This page stopped because of a fault in RustRaven. The rest keeps working.</p>
        <p className="data wrap-anywhere text-secondary select-text">{message}</p>
        <button
          type="button"
          className="button"
          // oxlint-disable-next-line react/no-set-state -- only classes can catch faults
          onClick={() => this.setState({ message: undefined })}
        >
          Try again
        </button>
      </div>
    );
  }
}
