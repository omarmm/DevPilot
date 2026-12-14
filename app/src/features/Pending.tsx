import { Hammer } from "lucide-react";
import { Card, EmptyState, PageHeader } from "../components/ui";
import type { SectionDef } from "../shell/sections";

/** Shown for sections whose migration is still in progress (see FEATURE_MIGRATION_MATRIX.md). */
export function Pending({ section }: { section: SectionDef }) {
  return (
    <>
      <PageHeader title={section.label} description={section.description} />
      <Card>
        <EmptyState icon={<Hammer size={20} />} title="Moving to the new DevPilot">
          This section is still provided by the classic DevPilot app, which stays installed and uses the same configuration. You can keep using it for this section in the meantime.
        </EmptyState>
      </Card>
    </>
  );
}
