import { locale } from "../stores/locale.svelte.js";
import { isProviderRefusal, parseBlocked } from "./contentSafety.js";
export { classifyOpenRouterError, type OpenRouterRecoveryKind } from "./openrouterUi.js";

/**
 * Turn a thrown prompt-assistant error into a toast the user can act on.
 *
 * The named cases are conditions the user can act on: a busy or missing model,
 * a request MooshieUI refused to send, and a hosted provider's own content
 * filter declining one, which reads as MooshieUI blocking it unless it says
 * otherwise. Everything else keeps the backend's own words: the llama-server
 * crash tail, the missing shared library, the health timeout. That detail is what makes a failed
 * enhance diagnosable, especially on headless server deployments where this
 * toast is the only signal anyone sees.
 */
export function mapLlmError(msg: string): string {
  if (msg.includes("comfy_insufficient_credits"))
    return locale.t("prompt_assistant.comfy_insufficient_credits");
  if (msg.includes("comfy_rate_limited"))
    return locale.t("prompt_assistant.comfy_rate_limited");
  if (msg.includes("comfy_invalid_key"))
    return locale.t("prompt_assistant.comfy_invalid_key");
  if (msg.includes("comfy_account_issue"))
    return locale.t("prompt_assistant.comfy_account_issue");
  if (msg.includes("openrouter_insufficient_credits"))
    return locale.t("prompt_assistant.openrouter_insufficient_credits");
  if (msg.includes("openrouter_free_rate_limited"))
    return locale.t("prompt_assistant.openrouter_free_rate_limited");
  if (msg.includes("openrouter_rate_limited"))
    return locale.t("prompt_assistant.openrouter_rate_limited");
  if (msg.includes("busy_generation")) return locale.t("prompt_assistant.busy_generation");
  if (msg.includes("no_vision_model")) return locale.t("prompt_assistant.no_vision_model");
  if (msg.includes("provider_no_vision")) return locale.t("prompt_assistant.provider_no_vision");
  if (msg.includes("describe_expired")) return locale.t("prompt_assistant.describe_expired");
  if (msg.includes("no_model")) return locale.t("prompt_assistant.no_model");
  const blocked = parseBlocked(msg);
  if (blocked) {
    // Name what tripped it, so a false positive is plain to see.
    if (blocked.character && blocked.minor && blocked.matched && blocked.sexual)
      return locale.t("prompt_assistant.blocked_minor_character_matched", {
        matched: blocked.matched,
        name: blocked.character,
        minor: blocked.minor,
        sexual: blocked.sexual,
      });
    if (blocked.character && blocked.minor)
      return locale.t("prompt_assistant.blocked_minor_character", { name: blocked.character, minor: blocked.minor });
    if (blocked.minor && blocked.sexual)
      return locale.t("prompt_assistant.blocked_minor_terms", { minor: blocked.minor, sexual: blocked.sexual });
    return locale.t("prompt_assistant.blocked_minor_content");
  }
  if (isProviderRefusal(msg)) return locale.t("prompt_assistant.provider_refused");
  const detail = msg.replace(/^Error:\s*/, "").trim();
  return detail
    ? `${locale.t("prompt_assistant.error_generic")}: ${detail}`
    : locale.t("prompt_assistant.error_generic");
}
