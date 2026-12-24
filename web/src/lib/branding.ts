import { createSignal } from "solid-js";
import { api } from "./api";
import type { Branding } from "./types";

const DEFAULT_LOGO_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 502.4 502.4">' +
  '<polygon fill="#707F7D" points="125.6,467.2 0,251.2 125.6,35.2 376.8,35.2 502.4,251.2 376.8,467.2"/>' +
  '<polygon fill="#617270" points="125.6,467.2 0,251.2 219.2,180.8 376.8,35.2 502.4,251.2 350.4,427.2"/>' +
  "</svg>";

export const DEFAULT_BRAND_LOGO = `data:image/svg+xml,${encodeURIComponent(DEFAULT_LOGO_SVG)}`;

export const DEFAULT_BRANDING: Branding = {
  title: "r3panel",
  description: "rock-style control panel",
  logo: DEFAULT_BRAND_LOGO,
};

const [branding, setBranding] = createSignal<Branding>(DEFAULT_BRANDING);

export { branding };

export async function loadBranding(): Promise<void> {
  try {
    const result = await api.get<Branding>("/v1/branding");
    setBranding({
      title: result.title || DEFAULT_BRANDING.title,
      description: result.description ?? DEFAULT_BRANDING.description,
      logo: result.logo || DEFAULT_BRAND_LOGO,
    });
  } catch {
    setBranding(DEFAULT_BRANDING);
  }
}
