import type { AuthorityInfo } from "../ipc/bindings/AuthorityInfo";
import { request } from "../ipc/client";
import { copy } from "../menus/copy";
import { revealFile } from "../menus/fileMenu";
import { confirmDone, run } from "../stores/notifications";
import { useOverlay } from "../stores/overlay";
import { formatTimestamp } from "../utils/format";
import { httpStatus } from "./store";

const trust = async () => {
  await request("http.certificate_trust");
  await httpStatus.refresh();
};

/** Creates and trusts the certificate if needed, and then goes on. `without` goes on without it. */
export function setUpDecryption(
  authority: AuthorityInfo | null,
  done: () => void,
  without?: { label: string; run: () => void },
) {
  if (authority?.trusted) {
    done();
    return;
  }
  useOverlay.getState().show({
    kind: "confirm",
    title: "Decrypt HTTPS?",
    message:
      "RustRaven needs a certificate that Windows trusts. It is made on this computer, and only your account can read its key. While it is trusted, whoever could steal that key could pretend to be any website to you. Requests then show everything, including passwords. Windows asks you once more. You can remove the certificate in the capture settings.",
    action: "Continue",
    confirm: async () => {
      // Asked again, because an attempt that Windows refused has created it already.
      const now = await request("http.status");
      if (!now.authority) await request("http.certificate_create");
      await trust();
      done();
    },
    other: without,
  });
}

/** The certificate that programs have to trust before their HTTPS can be decrypted. */
export function Certificate({ authority }: { authority: AuthorityInfo | null }) {
  const show = useOverlay((state) => state.show);
  if (!authority) {
    const create = () =>
      run(async () => {
        await request("http.certificate_create");
        await httpStatus.refresh();
      });
    return (
      <p className="text-secondary">
        There is no certificate for decrypting HTTPS yet.{" "}
        <button type="button" className="text-accent hover:underline" onClick={create}>
          Create one without trusting it
        </button>
      </p>
    );
  }
  const remove = () =>
    show({
      kind: "confirm",
      title: "Remove the certificate?",
      message: "Windows stops trusting it, and its key is deleted.",
      action: "Remove",
      confirm: async () => {
        await request("http.certificate_remove");
        await httpStatus.refresh();
        confirmDone("Certificate removed");
      },
    });
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
      <span title={`SHA-256 ${authority.fingerprint}`}>{authority.name}</span>
      <span className={authority.trusted ? "text-medium" : "text-secondary"}>
        {authority.trusted ? "Trusted by Windows" : "Not trusted by Windows"}, valid until{" "}
        {formatTimestamp(authority.expires_at).slice(0, 10)}
      </span>
      {!authority.trusted && (
        <button
          type="button"
          className="button"
          onClick={() => setUpDecryption(authority, () => undefined)}
        >
          Trust in Windows
        </button>
      )}
      <button
        type="button"
        className="button"
        onClick={() => run(async () => revealFile(authority.file))}
      >
        Show file
      </button>
      <button
        type="button"
        className="button"
        onClick={() => copy(authority.fingerprint, "SHA-256")}
      >
        Copy SHA-256
      </button>
      <button type="button" className="button" onClick={remove}>
        Remove
      </button>
    </div>
  );
}
