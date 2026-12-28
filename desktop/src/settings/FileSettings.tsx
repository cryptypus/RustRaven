import { Fact, Facts, FilePath } from "../components/Details";
import { useSystem } from "../stores/system";

/** Where RustRaven keeps its own files, and which version wrote them. */
export function FileSettings() {
  const { settings, status } = useSystem();
  if (!settings || !status) return null;
  return (
    <Facts>
      <Fact name="Settings">
        <FilePath>{settings.path}</FilePath>
      </Fact>
      <Fact name="Database">
        <FilePath>{status.database.path}</FilePath>
      </Fact>
      <Fact name="Logs">
        <FilePath folder>{status.log_folder}</FilePath>
      </Fact>
      <Fact name="RustRaven version">
        <span className="data">{status.version}</span>
      </Fact>
    </Facts>
  );
}
