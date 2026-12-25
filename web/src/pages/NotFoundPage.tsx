import { A } from "@solidjs/router";
import { EmptyState } from "../components/ui/Feedback";

export function NotFoundPage() {
  return (
    <div class="stack">
      <EmptyState title="Page not found">
        <A href="/">Return to the panel home</A>
      </EmptyState>
    </div>
  );
}
