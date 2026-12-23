import { Button } from "./Button";
import { toast } from "./Toast";

export function CopyField(props: { label: string; value: string; mono?: boolean }) {
  async function copy(): Promise<void> {
    try {
      await navigator.clipboard.writeText(props.value);
      toast.success(`${props.label} copied`);
    } catch {
      toast.error("Could not copy to clipboard");
    }
  }
  return (
    <div class="copy-field">
      <span class="copy-label">{props.label}</span>
      <div class="copy-row">
        <code class={props.mono === false ? undefined : "mono"}>{props.value}</code>
        <Button type="button" size="sm" variant="ghost" onClick={() => void copy()}>
          Copy
        </Button>
      </div>
    </div>
  );
}
