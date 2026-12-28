import { open } from "@tauri-apps/plugin-dialog";

/** Windows' own dialogs. They return `null` when the user cancels. */
export async function chooseFolder(title: string): Promise<string | null> {
  return open({ title, directory: true });
}

export async function chooseFile(
  title: string,
  name: string,
  extensions: string[],
): Promise<string | null> {
  return open({ title, filters: [{ name, extensions }] });
}
