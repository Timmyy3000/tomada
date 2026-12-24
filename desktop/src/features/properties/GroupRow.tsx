import { Button } from "../../components/Button";
import { PropertyRow } from "../../components/Section";
import { Select } from "../../components/Select";
import { partIn, partsOf } from "../../domain/parts";
import type { Sequence } from "../../domain/types";
import { keyLabel } from "../../platform";
import { useEditorApi } from "../../state/store";
import { putIn, type Member } from "../timeline/partEdits";
import styles from "./parts.module.css";

/** Which part something is in, with the way out; or, where the film has parts, the way into one. */
export function GroupRow({ seq, group, member, disabled }: { seq: Sequence; /** The group it is in, as the project has it. */ group: string | undefined; member: Member; disabled: boolean }) {
  const api = useEditorApi();
  if (api.getState().unsupported("group")) return null;
  const say = (why: string | null) => void (why && api.getState().notify(why));
  const now = partIn(seq, group);
  if (now)
    return (
      <PropertyRow label="In the group">
        <span className={styles.on}>{now.path}</span>
        <Button title="It stays where it is" disabled={disabled || now.locked} onClick={() => void putIn(api, member, null).then(say)}>
          Take out
        </Button>
      </PropertyRow>
    );
  const parts = partsOf(seq).filter((p) => !p.locked);
  if (!parts.length || disabled) return null;
  return (
    <PropertyRow label="Group">
      <Select label="Group" value="" options={[{ value: "", label: "None" }, ...parts.map((p) => ({ value: p.path, label: p.path }))]} onChange={(path) => path && void putIn(api, member, path).then(say)} />
    </PropertyRow>
  );
}

/** Several clips that aren't in a group yet can go as one. */
export function GroupThem({ onGroup }: { onGroup: () => void }) {
  return (
    <div className={styles.unlock}>
      <span>Move these as one</span>
      <Button title={`They stay where they are  ${keyLabel("Ctrl+G")}`} onClick={onGroup}>
        Group
      </Button>
    </div>
  );
}
