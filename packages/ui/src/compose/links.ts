import { hrefOf } from "../nav";
import type { TemplateKind } from "./model";

/** Where an entity of each kind is edited. */
export function entityHref(kind: TemplateKind, id: string): string {
  if (kind === "flow") return hrefOf({ tab: "flows", flow: id });
  if (kind === "component") return hrefOf({ tab: "surfaces", component: id });
  return hrefOf({ tab: "custom-connections", customConnection: id });
}
