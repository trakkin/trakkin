import { error } from "@sveltejs/kit";

export function load({ params }: { params: { tab: string } }) {
  switch (params.tab) {
    case "connections":
    case "providers":
    case "sources":
      return { tab: params.tab };
    default:
      error(404, "Integration view not found");
  }
}
