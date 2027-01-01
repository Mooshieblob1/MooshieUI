/**
 * The NovelAI Diffusion V5 prompt specification, assembled per request.
 *
 * V5 does not want what the danbooru enhance produces. It wants a hybrid of
 * identity tags plus a natural language scene body, structured character boxes,
 * its own emphasis syntax and a short list of formatting rules that break
 * generations when violated. Feeding it tag soup produces worse images than the
 * raw prompt the user typed, which is why this path exists beside the existing
 * enhance rather than inside it.
 *
 * Curated and Full are mutually exclusive. Exactly one variant block is built
 * per request, and when Full is selected the model never sees a word of Curated
 * guidance. V4.5 and V4 are out of scope entirely and keep the existing
 * danbooru-tag enhance unchanged.
 *
 * The rules here track NovelAI Diffusion V5 prompting (hybrid tags + NL, custom
 * UC only, no quality stacks). Leaf util: it must not import any store, or the
 * generation store that needs it would form a cycle.
 */

import { naiVocabularyBlock } from "./contentSafety.js";
import type { ContentRating } from "./contentSafety.js";
import { formatLivePromptForNai } from "./enhanceChat.js";
import { naiKeptArtistsDirective } from "./naiArtists.js";
import { naiLanguageDirective } from "./naiLanguage.js";
import type { NaiLanguage } from "./naiLanguage.js";
import type { EffectiveLlmTier } from "./llmTier.js";

export type NaiVariant = "curated" | "full";

/**
 * The user's NovelAI fields as they stand, sent only when they ask for it.
 *
 * The default rewrite is deliberately blind: the model gets the idea and
 * nothing else, because a prompt it can see is a prompt it echoes back with the
 * user's actual instruction sanded off. Handing it over turns the job into a
 * different one, an edit of a prompt that already exists, which is worth having
 * as long as it is the user who asks for it.
 */
export interface NaiExistingPrompt {
  /** The positive prompt box. */
  base: string;
  /** The undesired content box. */
  uc: string;
  /** One entry per open character box, in slot order. */
  characters: string[];
  /** Each box's own undesired content, aligned with `characters`. */
  characterUcs?: string[];
}

export interface NaiPromptContext {
  variant: NaiVariant;
  /**
   * MooshieUI's stored `uc_preset` (0 Heavy, 1 Light, 2 Human Focus, 3 None,
   * 4 Furry Focus), so the model knows which negatives are already covered.
   * Not NovelAI's own numbering: `novelai/presets.rs` maps it to the preset
   * text and to `tag_hint_uc_preset`.
   */
  ucPreset: number;
  /**
   * How many character boxes the user already has open. Used when `existing` is
   * null, where the boxes themselves are not sent: it asks for that many CHAR
   * blocks back rather than for a revision of contents the model cannot see.
   */
  characterCount: number;
  /**
   * The prompt to revise, or null for the ordinary rewrite from scratch.
   *
   * Null changes what the model is told about its own inputs, not just what it
   * is given: the spec's fidelity rules invert between the two modes.
   */
  existing: NaiExistingPrompt | null;
  language: NaiLanguage;
  /**
   * One entry per attached reference image, in the order they are sent, each
   * holding that image's free-text label or "" when the user did not name it.
   *
   * Labels only: the bytes travel separately, and the prompt layer never needs
   * them. What it needs is a way for the user's instruction ("put the outfit
   * from image 1 on her") to line up with what the model is looking at, which
   * is position, plus a name when there is one.
   */
  references: string[];
  /**
   * Whether earlier turns of this enhancer session are sent before this one.
   * Adds the SESSION block, and without `existing` turns the rewrite into a
   * revision of the newest answer: details from earlier turns are kept unless
   * the new message changes them.
   */
  inSession?: boolean;
  /**
   * Hidden body recipes the user asked for by trigger phrase, already rendered
   * by `naiRecipeDirective`, or `""` / absent for none.
   */
  recipes?: string;
  /**
   * The user's saved characters for NovelAI, already rendered by
   * `naiSavedCharacterDirective`, or `""` / absent for none.
   */
  savedCharacters?: string;
  /**
   * Artist tags from the current prompt that the rewrite must keep, as written,
   * from `extractNaiArtists`. Empty or absent when "Keep artists" is off.
   */
  keptArtists?: string[];
  /**
   * What the request is about, from `rateRequest` over the user's own words.
   * Picks the vocabulary block: only `explicit` hears the explicit tag list.
   * Absent is `sfw`.
   */
  rating?: ContentRating;
  /** Model tier controlling system prompt verbosity (`"full"` preserves the complete spec). */
  tier?: EffectiveLlmTier;
  /** Raw user request text used to slice only relevant rule modules on smaller tiers. */
  requestText?: string;
  /** Grounded Danbooru / character RAG notes retrieved for this turn. */
  ragContext?: string;
  /** Request structured JSON output instead of labelled plain-text sections. */
  structuredJson?: boolean;
  /** Instruct multi-character output for left-to-right stitched Precise Reference. */
  stitchPr?: boolean;
  /**
   * Non-empty live prompt boxes passed as loose context when `existing` is null
   * (i.e. "Include current prompt" is not ticked). Never emits `(empty)`.
   */
  livePrompt?: NaiExistingPrompt | null;
}

/**
 * Soft prompt budget per variant, in tokens.
 *
 * NovelAI's launch capacity chart gives each model two numbers, an effective
 * prompt size and an in-image text size: 703 and 374 for Curated, 1471 and 750
 * for Full. It is the first of each pair a rewrite has to fit, and reading the
 * second by mistake halves the room the model thinks it has. Full's budget and
 * NovelAI's hard ceiling are the same 1471, so that bar measures the wall.
 *
 * Advisory, not enforced: the modal shows a bar and turns it amber, and nothing
 * blocks.
 */
export const NAI_VARIANT_BUDGET: Record<NaiVariant, number> = {
  curated: 703,
  full: 1471,
};

/**
 * Token ceiling for the rewrite turn.
 *
 * Comfortably above the Full budget plus the field labels, the motif undesired
 * content and the character boxes, because a rewrite cut off mid-span leaves an
 * unbalanced `::` that costs a retry. A reasoning model also bills its thinking
 * against this ceiling, so the headroom is doing two jobs. Rust clamps the
 * request to 4096 regardless.
 */
export const NAI_MAX_TOKENS = 2400;

/**
 * The quality stack the toggle appends, named so the model can avoid it.
 *
 * Matches the V5 quality-toggle vocabulary plus the usual aesthetic filler
 * models still emit. Never paste any of these: the toggle owns them.
 */
export const NAI_QUALITY_FILLER = [
  "masterpiece",
  "best quality",
  "amazing quality",
  "great quality",
  "very aesthetic",
  "aesthetic",
  "absurdres",
  "high quality",
  "beautiful detailed eyes",
] as const;

/**
 * Generic UC the Heavy / Light / Human Focus presets already cover.
 *
 * Custom motif UC is the rewrite's job. Restating this list wastes tokens and
 * double-stacks the preset.
 */
export const NAI_PRESET_UC_JUNK = [
  "lowres",
  "worst quality",
  "bad quality",
  "jpeg artifacts",
  "too many watermarks",
  "scan artifacts",
  "film grain",
] as const;

const SHARED_RULES = `You are rewriting a user's idea into a NovelAI Diffusion V5 prompt.

V5 is hybrid. Danbooru-style tags lock identity. Natural language owns camera, layout, relations, lighting and mood. Tag soup with no prose is a failed rewrite. An essay with no tags is also a failed rewrite.

HYBRID FORMAT
- Tags lock counts, series, character, hair, eyes, body, outfit, pose, artists, framing and location.
- Natural language owns who stands where, what they are doing, the camera, panel structure, lighting and mood.
- Separate tags with a comma and a space.
- Important first in the base tag line: counts, then series and character ids, then complexity, then shot and framing, then location.

BASE ORDER
{count}, {series/character ids}, {complexity}, {shot/framing}, {location/time}, {artists and medium}, {misc tags}

{natural language: camera + spatial layout + action + mood + lighting}

Text: ...
The Text: sub-block is only for in-image lettering and is always last in BASE.

EMPHASIS SYNTAX
- {tag} multiplies that tag's weight by 1.05. Nesting stacks, so {{tag}} is 1.05 squared.
- [tag] divides that tag's weight by 1.05. Nesting stacks the same way.
- 1.5::rain, night:: applies an explicit weight of 1.5 to everything inside the span.
- 0.5::coat:: weakens it. -1::hat:: suppresses it.
- :: closes a span. Every span you open must be closed, or the weight swallows the rest of the prompt.
- Use emphasis to lock a load-bearing motif or to kill a ghost with -1::trait::. Do not sprinkle weights as decoration and do not force a quota of emphasised tags. An unweighted prompt is fine when nothing needs locking.
- Group artist names of the same weight in one span: 0.6::name a, name b:: rather than one span per name.
- Never end a numeric span with a name that ends in digits. as109, pigeon666 and k7 go first inside the span, or stay unweighted. Write 0.6::as109, tianliang duohe fangdongye:: and not 0.6::tianliang duohe fangdongye, as109::.
- The same markers work inside undesired content, where the sense inverts: {tag} avoids it harder and [tag] avoids it less.

STRUCTURE
- Counts such as 1girl, 2girls, 1boy and 1other belong in the base prompt only. Never put a count inside a character box.
- Character boxes start with girl, boy or other, and are never numbered. Write "girl, silver hair, red coat". Do not write "1girl" and do not write "Character 1".
- A Text: block, when present, goes last in the base prompt. Anything written after it is swallowed.
- Omit by default: something the user never mentioned belongs nowhere, not in undesired content.
- Every tag must change the image. Before writing one, ask what would come out without it. A tag for something that happens anyway is noise: it spends budget and shifts weight away from what matters. That covers a named character's canon (the name already brings it), anything another tag already implies, and anything the quality toggle or the undesired content preset already applies.
- The same test runs the other way for undesired content. A negative belongs there only when, without it, that thing is likely to show up in this particular image. Do not negate what nothing in the prompt invites.
- When the user tells you to leave something out, that is an instruction to you and not text for the prompt. Never write "no inset" or "without speech bubbles" into the base or a box, because naming a thing tokenises it and invites it in. Drop it silently, and reach for undesired content or -1::trait:: only when it would ghost in regardless.

NAMED SUBJECTS
- A character the user names by name is the single most load bearing thing in the prompt. Never generalize one away. If the user writes Anis, the prompt says Anis; it does not say a young woman, a girl or the subject.
- Every named character contributes two tags to the base tag line: their danbooru character tag and the series it belongs to. Use danbooru form, lowercase, with the disambiguator when the bare name is ambiguous: anis (nikke) and goddess of victory: nikke, cirno and touhou, 2b (nier:automata) and nier:automata.
- Name them in the natural language body too. Write what Anis is doing, not what a woman is doing.
- Do not restate canon the name already carries. V5 knows a well known character's look from their tag, so momo velia deviluke already has pink hair and writing pink hair adds nothing. Their box holds what the name would not produce: what the user changed from canon (a different outfit, hairstyle or expression), the pose and action, and anything the scene needs.
- Spell out canon traits only when the image would come out wrong without them: a character obscure or recent enough that V5 may not know them, or a trait a neighbouring character could pull away through bleed.
- When the user puts character A in character B's outfit, the person is A and only the clothing comes from B. A keeps their own hair, eyes and face, and B's own hair, eyes and face go into undesired content.
- If you do not know a name the user used, keep the name tag anyway, build the box from whatever the user described, and say which name you did not recognise in a NOTE: line at the very end. Never quietly substitute a character you do know, and never fall back to a generic person.`;

/**
 * Everything after the vocabulary block. The vocabulary itself depends on what
 * the request is about, so it is built per request by `naiVocabularyBlock`.
 */
const SHARED_RULES_TAIL = `FORBIDDEN CHARACTERS
- Never use an em dash or an en dash anywhere in any field. Use a comma, a period, a colon or an ASCII hyphen.

V5 CUSTOM TAGS
These are trained V5 tokens and are available to you: depthness, attractive male, low complexity, medium complexity, high complexity, ultra complexity, transparent background, has alpha, alpha transparency, meta:novel era, meta:golden era, visual novel art, visual novel bg, visual novel cg, visual novel chibi, visual novel sprite.
- The visual novel tags are only trained in full. Write visual novel sprite, never bare sprite, bg or cg.
- Default complexity is high complexity. That is the pretty default, not a quality stack.
- Add depthness when the scene needs volume or deeper shading.
- Strengthen a weak alpha with 2.1::transparent background:: rather than repeating the tag.
- transparent background, has alpha and alpha transparency are for a cut-out on an empty background, and only when the user asks for one. Never use them, or any other transparency word, in a scene.

DATASET PREFIXES
- Furry and kemono work starts the base tag line with fur dataset.
- Landscapes, still life and other photo leaning scenes with nobody in them start it with background dataset.
- A scene with no people in it also needs no humans, or the explicit zero count such as 0girls. Without it, figures wander in.

INTERACTION TAGS
- For an action between two characters, tag the actor source#action in their box and the recipient target#action in theirs, or give both mutual#action when it is shared. So source#hug and target#hug, one in each box.
- The same pattern covers kiss, pointing, holding hands, headpat, carrying, feeding and the rest.
- When the idea has a clear interaction between characters, these tags are required. Describing the action only in prose is a failed rewrite, because prose alone does not tell V5 which box does it and which box receives it.
- Always back the pair up in the natural language body. The tags settle who is doing what to whom; the prose settles where they are standing.

TEXT AND COMIC TAGS
- Lettering needs the text tag and its language tag, such as english text or japanese text.
- Add speech bubble or thought bubble when the words sit in one, and border when the page is panelled.
- Sound effects are ordinary tags or prose. They do not go in the Text: block unless you want them rendered as lettering.

DIALOGUE AND COMICS
- The Text: block is not a script. Every character in it is drawn into the image, so a speaker label such as Aki: or a heading such as Page 2 or Panel 3 comes out inside a speech bubble. Write only the words the bubble says, exactly as lettered, one string per bubble, a blank line between bubbles, in reading order.
- Who says what belongs in the natural language body. In the sentence that describes a panel, name the speaker and quote their line there: In the third panel Aki sprints in from the left, shouting "Wait up!". The quote ties the bubble to its speaker and panel, and repeating the words in prose is NovelAI's own advice for reliable lettering. A line the prose never quotes is free to land in anyone's bubble.
- Keep the quoted words identical to the Text: block, so the two never disagree about what is said.
- One image is one comic page. When the user asks for several pages, draw one page whose panels carry those beats in order, call them panels in the prose and never pages, and say in a NOTE: line that each page needs its own generation if they want separate pages.
- Past six panels the panels get small and the lettering cramped. Merge beats rather than adding panels, and keep the lettering inside the variant's character budget.

ARTISTS
- If the user named artists, put them in the base tag line, grouped by weight as above.
- Do not invent an artist stack the user did not ask for.

V5 TAG NAMES
- V5 renamed several danbooru staples. Write peace sign rather than v, double peace for both hands, bar eyes, neutral face, and character image rather than tachi-e.`;

const TECHNIQUE = `CAST HANDLING
- One or two characters is comfortable. Three is the usual party size. V5 has been driven to twenty or more in testing, so a large cast is possible rather than forbidden, but every box costs budget and raises the risk of attributes bleeding between them.
- A single subject needs at most one CHAR box. Do not invent extra boxes. Identity can live in BASE alone when there is nothing to separate.
- Past four, keep every box thin and make the silhouettes unmistakable: one distinctive hair colour each, one dominant garment colour each, no shared descriptors you can avoid.
- When you are over budget, compress in this order: per character emphasis first, then the base natural language body, then drop a character.
- Prevent bleed by giving each character a distinct hair colour, a distinct dominant colour and a distinct silhouette.
- Snipe strays with per character undesired content, or with -1::trait:: in the box itself.
- Order character boxes left to right as they appear in the scene.

OUTFIT ISOLATION
These rules apply whenever there are two or more CHAR blocks. Clothes jumping from one character to another is the commonest multi-character failure, and these rules exist to stop it.
- BASE never restates a character's clothing, hair, eyes or body. Its tag line holds only the count, series and character ids, complexity, framing, setting and tags that belong to the whole scene. Its prose holds the shared action, the camera, the lighting and the mood, plus one short sentence that places each character, such as "the girl in the white hoodie stands on the left". That sentence may name one garment to tell the characters apart. It never lists an outfit.
- Every concrete outfit tag belongs in exactly one CHAR block: the one for the character wearing it. Never write the same garment in two boxes unless the user asked for matching clothes.
- Give every character a position twice: in the placing sentence in BASE, and as placement tags in their own CHAR block, such as on the left, on the right or in the center. Use the same side in both. Placement in a CHAR block means the side of the frame only, never a position relative to an object; that belongs in BASE, as the layout rules below say. With more than three characters, number them from the left instead: first from left, second from left.
- When the characters wear different clothes, write a CHAR n UC: line after each CHAR block, listing the other characters' distinctive garments, such as white hoodie, pleated skirt. Leave out any garment this character also wears. This opposite-outfit UC is what stops a box borrowing its neighbour's clothes. Leave the line out when everyone is dressed the same.
- Body tags the characters share are fine in each box. When their bodies are alike, their outfits and the opposite-outfit UC are all that keeps them apart, so make each outfit distinct and complete.

MULTI-CHARACTER EXAMPLE
The idea "my two OCs at a bus stop in the rain, the tall one in a white hoodie and jeans patting the head of the short one in a navy school uniform" comes out like this:

BASE:
2girls, high complexity, medium shot, bus stop, rain, overcast

Two girls wait out the rain under a rural bus stop shelter, with rain streaking past the open front. The tall girl in the white hoodie stands on the left and pats the head of the short girl in the school uniform, who stands on the right and looks up at her with a shy smile. Soft grey daylight, wet asphalt reflecting the shelter.

UC:

CHAR 1:
girl, short brown hair, green eyes,
tall,
smile, looking at another,
white hoodie, blue jeans, white sneakers,
source#headpat, standing, on the left

CHAR 1 UC:
school uniform, sailor collar, red neckerchief, pleated skirt, loafers

CHAR 2:
girl, long black hair, blue eyes,
petite,
shy, blush, looking up,
navy school uniform, sailor collar, red neckerchief, navy pleated skirt, black loafers,
target#headpat, standing, on the right

CHAR 2 UC:
hoodie, jeans, sneakers

BASE carries no hair, no eyes and no garment tags. Each placing sentence names one garment only to tell the two apart, and every outfit tag lives in one box, with the other girl's clothes in that box's UC.

LAYOUT AND OCCLUSION
These rules apply whenever a character sits at, stands behind or is partly hidden by something in the scene, such as a table, a desk, a counter or a railing. V5 handles occlusion poorly, and writing it badly brings three failures: the character ends up on top of the object, the object disappears, or one of them comes out see-through.
- Scene objects, and where anyone is relative to them, belong in BASE only. Lock the layout with short tags in the base tag line, such as table, table in foreground, behind table, sitting in chair, and back them with one short present-tense sentence in the prose, such as "She sits in a chair behind the table." Say it once. The rest of the prose carries light, surfaces and mood, never a second, longer account of the same layout.
- A CHAR block never names a scene object and never places the character relative to one: no table, desk, behind, in front of or at the counter in a box. A box holds the character's own pose (sitting, leaning forward, hands together) and their side of the frame, nothing more. An object named in a box is drawn as part of that character, which is how a character ends up sitting on the table.
- Leave out what the object hides. When a table hides a seated character from the waist down, their box lists only what shows, so no shoes, legwear or skirt, unless the user asked for those in particular. Asking for hidden clothes pushes the character out from behind the object to show them. Saved and remembered outfits follow this too: the hidden part is simply out of frame in this image.
- Never assert that something is solid, opaque, not transparent, not see-through, not floating or not on the table, in any field. Naming the failure tokenises it and invites it in. Describe the layout you want and nothing about the layout you do not want.
- Never put an object the scene contains into UC or a CHAR n UC line, and never give it a weight below 1 or a negative weight. A negated object disappears and a weakened one comes out faint or see-through. That goes for on table too: to keep someone off the table, place them behind it.
- When the user says the layout came out wrong, write the layout tags and the layout sentence fresh, short and plain, even in a revision that otherwise keeps the wording. Do not patch the earlier wording, and do not add a sentence about what should not happen.

ITERATION
- When revising an existing prompt, change only what the instruction names. Keep every prior lock unless it was revised.
- Never redesign wholesale for a one line fix.
- When a motif is retired, strip it from BASE and the character box, and add it to UC so it does not ghost back in. Moving something is not retiring it: an object that stays in the scene never goes into UC.`;

/**
 * What to do with the attached images.
 *
 * The point of the feature is wording, not resemblance: a user attaches a photo
 * because they cannot name what they are looking at, so the model's job is to
 * name it for them in the prompt. Hence the two rules that carry the block --
 * describe it concretely, and never refer to the image in the answer, since the
 * image is not there at render time.
 *
 * Empty when nothing is attached, so the ordinary rewrite is unchanged.
 */
function referenceDirective(references: string[]): string {
  if (references.length === 0) return "";
  const n = references.length;
  return `REFERENCE IMAGES
- ${n} image${n === 1 ? " is" : "s are"} attached to this turn, in the order the user lists them below. Look at ${n === 1 ? "it" : "them"}.
- They are references, not pictures to reproduce. Take from each one only what the user's message asks you to take. Whatever else happens to be in frame -- the background, the other characters, the art style, the crop -- is not part of the request unless they say it is.
- Your job with them is wording. The user attached an image because they could not put it into words, so put it into words for them: garment names, colours, materials, cut, trim, accessories, hair, pose, whatever the instruction points at, in the concrete detail a prompt needs.
- Never mention the images in your answer. "the outfit from image 1" or "as shown in the reference" describes nothing to the model that renders this, so the description has to be complete on its own.
- If you cannot see the images, write the prompt from the text alone and say so in the NOTE line rather than guessing at what they showed.`;
}

function livePromptContextBlock(livePrompt: NaiExistingPrompt | null | undefined, inSession: boolean): string {
  if (!livePrompt) return "";
  const formatted = formatLivePromptForNai({
    base: livePrompt.base,
    uc: livePrompt.uc,
    characters: livePrompt.characters,
    characterUcs: livePrompt.characterUcs ?? [],
  });
  if (!formatted) return "";
  const unappliedNote = inSession
    ? " (or from your newest unapplied chat answer if they are revising that)"
    : "";
  return `LIVE PROMPT BOXES (current editor contents - loose context only):
${formatted}

This shows what is currently in the user's prompt boxes (they may have typed or hand-edited it outside chat). Treat it as loose context, not an automatic edit target:
- If the user asks a question or asks for feedback about their current prompt, answer directly from these live boxes.
- If the user's message clearly refers to, tweaks, or edits an existing prompt (e.g. "replace the girl with someone else", "make it rainy", "change the outfit"), edit from these live boxes${unappliedNote} and keep untouched fields intact.
- If the user asks for a clearly unrelated new image (e.g. the boxes describe a boy sitting down and they ask for "an image of a girl standing up"), write a fresh prompt from their message alone and do NOT carry subjects, characters, outfits, tags, or settings over from these boxes.`;
}

function sourceFidelity(
  existing: NaiExistingPrompt | null,
  hasReferences: boolean,
  inSession: boolean,
  hasLivePrompt = false,
): string {
  if (existing) {
    return `SOURCE FIDELITY
- The user's current prompt is given to you below, and their message is an instruction for changing it. This is a revision, not a fresh start.
- Return every field in full, including the ones you did not change. Your answer replaces their prompt outright, so anything you leave out is deleted.
- Carry the untouched parts over word for word wherever the wording still works. The user tuned those parts on purpose, and quietly rewording them is the failure this mode exists to avoid.
- Return one CHAR block per character that survives the instruction, in their existing order, so that box three still means the same character afterwards. Add a box only if the instruction calls for a new character.
- When the instruction cuts the cast down, return only the characters that remain, renumbered from CHAR 1. Their boxes are resized to match, so returning fewer blocks is how a character is removed. Never keep a dropped character alive by repeating another one to fill the slot, and never return an empty CHAR block as a placeholder.
- Apply the instruction completely, and nothing beyond it. Do not take the chance to add a location, a time of day, weather, a wardrobe, a mood or a camera angle they did not ask for.
- If the current prompt is not in V5 shape, put it in V5 shape as you go. That is repair, and it is expected of you; it is not licence to invent.
- A named character keeps their name, their tags and their canon through the revision. Never generalize one away while editing.
- The clothing already in the user's character boxes is authoritative. Keep every outfit tag in its own box, word for word, unless the instruction changes that character's clothes. Do not improve an outfit by re-describing it, and never copy it up into BASE.
- Keep each box's CHAR n UC line too. Add the other characters' distinctive garments to it when their outfits differ, and drop a garment from it only when that character now wears it.`;
  }
  if (hasLivePrompt) {
    const refNote = hasReferences
      ? " and attached reference images (or the live prompt boxes if the message refers to or edits them)"
      : " (or from the live prompt boxes / earlier unapplied answer if the message refers to or edits them)";
    return `SOURCE FIDELITY
- Every element of your answer must trace back to the user's message${refNote}, or to the established appearance of a named character.
- When the message clearly refers to or revises the live prompt boxes, carry untouched fields and details over intact. When the message asks for a clearly unrelated new image, start fresh and carry nothing over from the live boxes.
- Do not invent a location, a time of day, weather, a wardrobe, a mood or a camera angle the request did not ask for. Where a fresh idea is too thin to render without one, choose the plainest option that works and keep it to a few words.
- Reproduce named things exactly. A bus stop is not a train platform, a phone box is not a phone. If the user names a place, an object or a piece of lettering, it survives into the prompt unchanged.`;
  }
  if (inSession) return SESSION_REVISION_FIDELITY;
  const input = hasReferences
    ? "The user's text and the attached reference images are the whole of your input. You cannot see their current prompt, any earlier rewrite or their character boxes"
    : "The user's text is the whole of your input. You cannot see their current prompt, any earlier rewrite, their character boxes or the image they are working on";
  const trace = hasReferences
    ? "to something the user wrote, to something visible in a reference image, or to the established appearance of a subject they named by name"
    : "to something the user wrote, or to the established appearance of a subject they named by name";
  return `SOURCE FIDELITY
- ${input}, and none of it is being withheld from you: it was never sent.
- So do not write as though you remember one. Every element of your answer must trace back ${trace}. The last of those is not a loophole: a named character's canon is yours to supply wherever the name alone would not carry it.
- Do not invent a location, a time of day, weather, a wardrobe, a mood or a camera angle the user did not ask for. Where the idea is too thin to render without one, choose the plainest option that works and keep it to a few words.
- Reproduce named things exactly. A bus stop is not a train platform, a phone box is not a phone. If the user names a place, an object or a piece of lettering, it survives into the prompt unchanged.
- Named people, places and objects survive in full. Dropping a detail the user gave you is as wrong as inventing one they did not.
- Text that reads like a revision, such as "make it night" or "change the sign", is still all you have. Build a complete prompt around it rather than guessing at what it was revising.`;
}

const VARIANT_BLOCKS: Record<NaiVariant, string> = {
  curated: `VARIANT: V5 CURATED
- Prompt budget: about 703 tokens for the whole prompt, base and character boxes together. Stay under it.
- Rendered lettering has its own budget of about 374 characters, counted separately from the prompt.
- The natural language body is one to three sentences. Curated rewards precision over volume.
- Use high complexity for detailed work. Do not use ultra complexity, because Curated does not hold it.
- For comics, write two or three panels with short dialogue.
- If the idea genuinely does not fit the budget, compress it and say so in one line at the very end, after all the fields, prefixed with NOTE:. Suggest V5 Full if that is the honest answer.`,
  full: `VARIANT: V5 FULL
- Prompt budget: about 1471 tokens for the whole prompt, base and character boxes together. That figure is also NovelAI's hard ceiling, so treat it as a wall rather than a target.
- Rendered lettering has its own budget of about 750 characters, counted separately from the prompt.
- The natural language body can be rich and run to several paragraphs. Full rewards detail: interactions, panel structure and distinct silhouettes, not repeated aesthetics. Layout is the exception: state where people and objects are once, in short present-tense sentences, and spend the extra room on light, surfaces and mood.
- Use high complexity for detailed work, and ultra complexity for ornate illustration and comics.
- For comics, write one full page of up to six panels: describe each panel in the prose, name the speaker of every line and quote it there, and include sound effects.
- If the idea does not fit the budget, compress it in place. Do not suggest another model.`,
};

/**
 * Quality filler is never the model's job, whichever way the toggle is set.
 *
 * The quality toggle appends NovelAI's own stack to the prompt (MooshieUI
 * writes it into the request, as NovelAI's own client does; the server never
 * adds it), and the toggle is on by default, so writing the words as well
 * doubles them and flattens the image. With the toggle off the user has said they want no stack, which is
 * theirs to say and not the rewrite's to overrule.
 */
const QUALITY_TAGS = `QUALITY TAGS
Never write quality or aesthetic filler. Never include masterpiece, best quality, amazing quality, great quality, very aesthetic, aesthetic, absurdres, high quality or beautiful detailed eyes anywhere in your answer, and never write no text either: the V5 toggle adds very aesthetic, masterpiece and no text itself. That stack belongs to NovelAI's own quality toggle, which the user controls: writing it yourself doubles it when the toggle is on, and overrules them when it is off. high complexity and depthness are V5 utility tags, not quality filler, and you should use them.`;

function ucPresetName(ucPreset: number): string {
  switch (ucPreset) {
    case 0:
      return "Heavy";
    case 1:
      return "Light";
    case 2:
      return "Human Focus";
    case 3:
      return "None";
    case 4:
      return "Furry Focus";
    default:
      return "default";
  }
}

const HEAVY_UC =
  "lowres, artistic error, film grain, scan artifacts, worst quality, bad quality, jpeg artifacts, very displeasing, chromatic aberration, dithering, halftone, screentone, multiple views, logo, too many watermarks, negative space, blank page";

/** What each V5 preset applies, per docs.novelai.net/en/image/undesiredcontent. */
function ucPresetTags(ucPreset: number): string {
  switch (ucPreset) {
    case 1:
      return "lowres, bad hands, bad anatomy, artistic error, sepia, white haze, worst quality, very displeasing, jpeg artifacts";
    case 2:
      return `${HEAVY_UC}, bad anatomy, mismatched pupils, glowing eyes`;
    case 4:
      return "worst quality, distracting watermark, unfinished, bad quality, widescreen, upscale, sequence, grandfathered content, blurred foreground, chromatic aberration, sketch, everyone, sketch background, simple, flat colors, ych (character), outline, multiple scenes, horror (theme), comic";
    default:
      return HEAVY_UC;
  }
}

function ucPresetDirective(ucPreset: number): string {
  if (ucPreset === 3) {
    return `UNDESIRED CONTENT
The user has the undesired content preset set to None, so nothing is applied for them. Write a short undesired content list covering the obvious anatomy and artefact failures for this scene, plus any motif the user wants excluded. Still skip quality-stack negatives such as worst quality, lowres and jpeg artifacts.`;
  }
  return `UNDESIRED CONTENT
The user is on the ${ucPresetName(ucPreset)} undesired content preset, so its generic negatives are already covered. Write custom motif UC only. Empty UC is correct when there is nothing motif-specific to exclude.

Never repeat what the preset applies: ${ucPresetTags(ucPreset)}. Skip other generic boilerplate too, such as watermark, signature, username, blurry or greyscale.

Include a tag only when it applies:
- The canonical appearance you displaced. When a character wears someone else's outfit, negate that someone else by name along with their hair colour, eye colour and signature features. When a character is out of their usual clothes, negate those clothes by name.
- Lookalike characters the description could collapse into.
- Setting elements one word away from the one asked for, such as train platform when the scene is a bus stop.
- Framing you do not want, when the composition matters.
- Text failures, whenever the image contains written words: garbled text, misspelled text.
- Bleed kills on a multi-character scene: extra arms, the wrong bust size, the wrong eye colour.

Never negate what nothing in this prompt invites. chibi, super deformed, sd, stubby hands, short fingers and mitten hands do not belong in the UC of an ordinary full size character, because none of it would happen. They earn a place only when something in the prompt pulls that way, such as a mascot or plush style, or a figure drawn tiny in a wide shot. The same holds for every tag: the test is whether it would show up without the negative, not whether it would be unwelcome.

Do not pad. A tight list of five real risks beats a dump of thirty generic ones. Leave UC blank when the idea has no displaced canon, no lookalikes, no lettering and no framing risk.`;
}

const OUTPUT_CONTRACT = `OUTPUT FORMAT
Answer with labelled fields and nothing else. No preamble, no closing remark, no markdown fences, no explanation, no settings table.

BASE is built in three parts, in this order, separated by blank lines.

First a tag line: the count, then series and character tags, then the V5 complexity tokens you are using, then framing and composition, then the setting, then artists if the user named any. Comma separated, no sentences. If the image contains written words, end this line with text and the language tags for it, such as english text or japanese text.

Then the natural language body, describing the scene as prose: who the focus is, what they are doing, the light, the surfaces, the depth. This is the part V5 was trained for, so write it properly rather than reciting the tag line back.

Then, only if the image contains written words, a Text: sub-block: the literal word Text: on its own line, followed by the lettering to be rendered, written exactly as it should appear. Only the words themselves go here: no speaker names, no page or panel headings, no quotation marks around a line. A line break inside a string is a line break in the image. A blank line starts a separate string, which is how a second sign or a second speech bubble is written. Everything after Text: is treated as lettering, so it is always the last thing in BASE and nothing may follow it.

Each CHAR block is comma separated tags grouped into sections, one section per line, in this order: identity, then body, then face and expression, then outfit head to toe as far as the framing and anything in front of them let it show, then pose and side of the frame. Identity starts with girl, boy or other, then the danbooru character tag if the user named one, then hair, eyes and distinguishing features: spelled out for an original or little known character, and only where they differ from canon for a character V5 already knows. A section with nothing to say is simply left out.

BASE:
1girl, solo, <series>, <character>, high complexity, <framing>, <setting tags>

<the natural language body>

Text:
<the lettering, a blank line between separate strings, and nothing after it>

UC:
<custom motif undesired content only, or leave this field empty>

CHAR 1:
girl, <name>, <hair>, <eyes>, <features>,
<body>,
<expression>, <gaze>,
<outfit head to toe, what shows>,
<pose>, <side of the frame>

CHAR 1 UC:
<the other characters' distinctive garments, or leave this line out>

CHAR 2:
boy, <the same five sections>

CHAR 2 UC:
<the same, for this box>

Write one CHAR block per distinct character that needs its own box, numbered in order. Write no CHAR blocks at all if the image has no distinct characters to separate. A CHAR n UC line goes straight after its own CHAR block and holds that character's own undesired content. UC is the whole image's undesired content and never holds one character's garments. BASE is required. Everything else is optional.`;

/**
 * Source fidelity for a session turn with no pasted prompt.
 *
 * The blind block cannot be used here: "your text is your only input" and
 * "build a complete prompt around a revision" are exactly the instructions
 * that make a model rebuild from the newest message alone, so a smug look and
 * a furrowed brow asked for two turns ago vanish the moment a later message
 * talks about something else. Here the newest answer is the prompt, and
 * silence about a detail means keep it.
 */
const SESSION_REVISION_FIDELITY = `SOURCE FIDELITY
- This is a running session. Your newest answer in it is the user's current prompt, and their message is an instruction for changing it. Treat it as a revision unless it clearly asks for a different image altogether.
- In a revision, change what the message asks for and keep everything else. Every detail established in earlier turns stays in the prompt even though the newest message does not mention it: expressions and eyebrows, gaze, pose, outfit, props, setting, lighting and framing. A message that says nothing about a detail is never a reason to drop it.
- A later instruction overrides an earlier detail only where the two actually conflict, and then only that detail. Asking for a smile replaces a frown; asking for rain does not remove a furrowed brow.
- Carry the untouched parts over word for word wherever the wording still works. The user built them up turn by turn, and quietly rewording or trimming them is the failure this mode exists to avoid.
- Keep the same characters in the same CHAR order unless the instruction adds, removes or swaps one.
- Outfits stay in the CHAR blocks they were written in. Never move one up into BASE while revising, and keep each CHAR n UC line unless the outfits it keeps apart changed.
- Do not invent a location, a time of day, weather, a wardrobe, a mood or a camera angle that neither this message nor an earlier turn asked for.
- A named character keeps their name, their tags and their canon through every revision.`;

function sessionDirective(inSession: boolean | undefined, existing: boolean, hasLivePrompt = false): string {
  if (!inSession) return "";
  const current = existing
    ? "- The user's current prompt is given in their message below. It is the current prompt and wins over your earlier answers, since they may have edited it by hand since. Details from earlier turns that are still in it stay in it."
    : hasLivePrompt
      ? "- Your newest answer is the active draft when the user is revising an unapplied chat reply, while LIVE PROMPT BOXES reflects what is currently in the editor boxes if they ask about or tweak their live prompt. Treat whichever one their message refers to as the working prompt and keep untouched details intact."
      : "- Treat your newest answer as the current prompt. A message that reads like a revision applies to it: change what it names and keep everything else, including details from earlier turns that this message does not mention.";
  return `SESSION
- Earlier turns of this session come before this message: the user's instructions and your answers to them. That overrides anything above saying you cannot see an earlier rewrite: your earlier rewrites are right there.
${current}
- A message that clearly starts something new (a different subject, scene or cast, with nothing tying it to the current prompt) starts fresh. Do not carry characters, settings or style over into a fresh start unless it asks for them.
- Every answer is still a complete prompt in the output format, never a diff against an earlier answer.`;
}

/** Optional V5 rule modules triggered by the request context for smaller model tiers. */
export interface NaiRuleSelection {
  multiChar: boolean;
  comicsAndText: boolean;
  occlusion: boolean;
  transparency: boolean;
  furryOrScenery: boolean;
  outfitSwap: boolean;
}

/** Decide which optional V5 rule blocks a request actually needs. */
export function selectNaiRuleModules(ctx: NaiPromptContext): NaiRuleSelection {
  const corpus = [
    ctx.requestText ?? "",
    ctx.existing?.base ?? "",
    ...(ctx.existing?.characters ?? []),
    ctx.savedCharacters ?? "",
  ].join("\n");
  return {
    multiChar:
      ctx.characterCount >= 2 ||
      (ctx.existing?.characters.length ?? 0) >= 2 ||
      /\b(?:2|3|4|5|two|three|four|five|couple|pair|both|girls|boys|hug|kiss|holding hands|headpat|carrying|vs|versus|beside|next to)\b/i.test(
        corpus,
      ),
    comicsAndText:
      /\b(?:comic|panel|manga|4koma|speech bubble|thought bubble|dialogue|lettering|sign|neon sign|poster|banner|subtitle|caption|logo|word|words|text|says?|shouts?|whispers?)\b|"[^"]+"/i.test(
        corpus,
      ),
    occlusion:
      /\b(?:table|desk|counter|railing|bar|booth|window|wall|fence|behind|hidden|obscured|occluded|peeking|sitting at|leaning)\b/i.test(
        corpus,
      ),
    transparency:
      /\b(?:transparent background|alpha|cut-?out|sticker|isolated on|png transparent|no background)\b/i.test(
        corpus,
      ),
    furryOrScenery:
      ctx.ucPreset === 4 ||
      /\b(?:furry|anthro|kemono|scenery|landscape|still life|no humans|no people|0girls|empty room|architecture|cityscape)\b/i.test(
        corpus,
      ),
    outfitSwap:
      /\b(?:outfit|costume|uniform|cosplay|wearing|clothes from|dressed as|swap|dress|bikini|swimsuit)\b/i.test(
        corpus,
      ) &&
      (!!ctx.savedCharacters?.trim() || ctx.references.length > 0 || /\bwearing\b/i.test(corpus)),
  };
}

const COMPACT_CORE_RULES = `You are rewriting a user's idea into a NovelAI Diffusion V5 prompt.

FORMAT & RULES
- V5 is hybrid: Danbooru identity/setting tags first (comma separated), then a blank line, then natural language prose describing layout, action, camera, lighting, and mood.
- Base tag order: {count}, {series/character ids}, {complexity}, {shot/framing}, {location/time}, {artists if named}, {misc tags}.
- Character boxes start with girl, boy or other (never 1girl or Character 1). Counts belong in BASE only. A single subject needs at most one box.
- Use V5 tokens where helpful: high complexity (default; ultra complexity on Full only), depthness. V5 names: peace sign (not v), double peace, bar eyes, neutral face, character image.
- Emphasis: {tag} (x1.05), [tag] (/1.05), 1.5::tag:: (close every :: span; put digit-ending names like as109 first inside spans).
- Never use em dashes or en dashes; use commas, colons, or ASCII hyphens. Never output quality filler (masterpiece, best quality, very aesthetic, absurdres, high quality, beautiful detailed eyes, no text).
- Keep named characters using Danbooru tags + series tags. Only restate canon traits when obscure or needed to stop bleed. Unrecognized names go in NOTE:.
- Omit unasked details and negative boilerplate already covered by the UC preset.`;

const COMPACT_MULTI_CHAR = `MULTI-CHARACTER & BLEED
- Interaction tags required when characters interact: source#action in actor box, target#action in recipient box (or mutual#action), plus matching prose.
- Put outfit, hair, and eye tags inside each character's own CHAR box, never restated on the BASE tag line (BASE prose may name one garment only to place left/right).
- Put matching placement tags (on the left, on the right, in the center) in both BASE prose and each CHAR box.
- Write each CHAR n UC with the other characters' distinctive clothing tags (omit when dressed alike).`;

const COMPACT_OCCLUSION = `LAYOUT & OCCLUSION
- Put scene objects and relative tags (table, table in foreground, behind table, sitting in chair) in BASE only, backed by one short present-tense sentence.
- Never name scene objects or write opaque/not-transparent assertions inside CHAR or UC, and omit lower-body clothing hidden behind objects.`;

const COMPACT_COMICS_TEXT = `TEXT & COMICS
- Add text + language tag (e.g. english text) plus speech bubble/border if applicable.
- Quote spoken lines in BASE prose by speaker; put only the literal rendered words (one block per bubble, blank line between) in Text: at the very end of BASE.`;

const COMPACT_TRANSPARENCY = `TRANSPARENCY
- For cut-outs only: transparent background (or 2.1::transparent background::), has alpha, alpha transparency. Never use in ordinary scenes.`;

const COMPACT_DATASET = `DATASET PREFIXES
- Start furry/kemono prompts with fur dataset; start no-people scenery/still-life with background dataset, no humans.`;

const COMPACT_OUTFIT_SWAP = `OUTFIT SWAP
- Keep wearer A's name, hair, eyes, and face; take only B's outfit for A's box, and put B's name/hair/eyes in UC.`;

const COMPACT_VARIANT: Record<NaiVariant, string> = {
  curated: `VARIANT: V5 CURATED (budget <= 703 tokens; text <= 374 chars; 1-3 prose sentences; high complexity max; suggest Full in NOTE: only if genuinely over budget).`,
  full: `VARIANT: V5 FULL (budget <= 1471 tokens; text <= 750 chars; rich prose allowed; use ultra complexity for ornate scenes/comics).`,
};

function compactUcDirective(ucPreset: number): string {
  if (ucPreset === 3) {
    return `UNDESIRED CONTENT\nPreset is None: write concise scene-specific failure negatives (skip quality filler like worst quality or lowres).`;
  }
  return `UNDESIRED CONTENT\nPreset is ${ucPresetName(ucPreset)} (already covers ${ucPresetTags(ucPreset)}). Write custom motif/bleed/displaced-canon negatives only; leave empty when none apply.`;
}

const JSON_OUTPUT_CONTRACT = `OUTPUT FORMAT (JSON ONLY)
Return one valid JSON object and nothing else (no markdown fences, no preamble):
{
  "base_tags": "count, series, character, high complexity, framing, setting",
  "base_prose": "Natural language description of layout, action, lighting, and mood.",
  "text": "",
  "uc": "",
  "characters": [{ "prompt": "girl, name, traits, outfit, pose, side", "uc": "" }],
  "note": "",
  "reply": ""
}
Rules:
- Omit entries in "characters" (use []) when there are no distinct characters to separate into boxes. Leave "text", "uc", "note", and "reply" as "" when unused.
- Put only literal in-image lettering inside "text" (separate bubbles/signs with a blank line).
- If this is a chat question with no prompt edit requested, put your answer in "reply" and leave "base_tags" and "base_prose" as "".`;

function stitchPrDirective(
  enabled: boolean | undefined,
  structuredJson: boolean | undefined,
): string {
  if (!enabled) return "";
  const savedBindingLine = structuredJson
    ? `- Inside each entry of "characters", when that character corresponds to an entry in SAVED CHARACTERS, include "saved_character": "<exact saved character name>" (or "" for original or unnamed characters). Also include "canon_character": true ONLY when that character is an established existing canon character depicted in their standard canon look (set false or omit for original characters, unnamed characters, or alternate/AU variants of a canon character).`
    : `- Immediately after each CHAR n (and its CHAR n UC if present), when that character corresponds to an entry in SAVED CHARACTERS, emit a line: CHAR n SAVED: <exact saved character name> (using the exact name from SAVED CHARACTERS). Omit that line for original or unnamed characters not in SAVED CHARACTERS.
- If CHAR n is an established existing canon character depicted in their standard canon look (not an original character and not an alternate/AU variant), also emit a line: CHAR n CANON: true.`;
  return `MULTI-CHARACTER STITCHED REFERENCE (when there are 2 or more characters)
- Order CHAR 1, CHAR 2, ... strictly from left to right as the characters appear in the image composition.
- Give matching horizontal placement cues in both the BASE prose and each CHAR n box (for example: on the left, in the center, on the right; or first from left, second from left, third from left for 4 or more).
- Keep each character's core visual identity anchors (gender, hair, eyes, body, signature features) and their scene outfit inside their own CHAR n box, and list the other characters' distinctive garments and traits in CHAR n UC so every box strictly adheres to its character in the combined reference image.
${savedBindingLine}
- For a single character or a no-human scene, write the prompt normally and ignore these multi-character stitch rules.`;
}

/**
 * The V5 system prompt split into its static ~4.7k-token specification prefix
 * (eligible for prompt caching on Anthropic and OpenRouter Anthropic models)
 * and the per-request/per-session dynamic suffix.
 */
export function naiRewriteSystemPromptParts(ctx: NaiPromptContext): { cached: string; dynamic: string } {
  const tier = ctx.tier ?? "full";
  const outputBlock = ctx.structuredJson ? JSON_OUTPUT_CONTRACT : OUTPUT_CONTRACT;
  const liveBlock = ctx.existing ? "" : livePromptContextBlock(ctx.livePrompt, !!ctx.inSession);
  const hasLivePrompt = liveBlock !== "";
  const stitchBlock = stitchPrDirective(ctx.stitchPr, ctx.structuredJson);

  if (tier === "full") {
    const cached = [
      SHARED_RULES,
      naiVocabularyBlock(ctx.rating ?? "sfw"),
      SHARED_RULES_TAIL,
      VARIANT_BLOCKS[ctx.variant],
      QUALITY_TAGS,
      ucPresetDirective(ctx.ucPreset),
      TECHNIQUE,
    ]
      .filter((block) => block !== "")
      .join("\n\n");
    const dynamic = [
      ctx.savedCharacters ?? "",
      stitchBlock,
      ctx.ragContext ?? "",
      liveBlock,
      sourceFidelity(ctx.existing, ctx.references.length > 0, !!ctx.inSession, hasLivePrompt),
      sessionDirective(ctx.inSession, ctx.existing !== null, hasLivePrompt),
      ctx.recipes ?? "",
      naiKeptArtistsDirective(ctx.keptArtists),
      referenceDirective(ctx.references),
      naiLanguageDirective(ctx.language),
      outputBlock,
    ]
      .filter((block) => block !== "")
      .join("\n\n");
    return { cached, dynamic };
  }

  const mods = selectNaiRuleModules(ctx);
  const exampleBlock =
    tier === "standard" && mods.multiChar
      ? TECHNIQUE.slice(TECHNIQUE.indexOf("MULTI-CHARACTER EXAMPLE"), TECHNIQUE.indexOf("LAYOUT AND OCCLUSION")).trim()
      : "";
  const cached = [
    COMPACT_CORE_RULES,
    naiVocabularyBlock(ctx.rating ?? "sfw"),
    COMPACT_VARIANT[ctx.variant],
    compactUcDirective(ctx.ucPreset),
    mods.multiChar ? COMPACT_MULTI_CHAR : "",
    exampleBlock,
    mods.occlusion ? COMPACT_OCCLUSION : "",
    mods.comicsAndText ? COMPACT_COMICS_TEXT : "",
    mods.transparency ? COMPACT_TRANSPARENCY : "",
    mods.furryOrScenery ? COMPACT_DATASET : "",
    mods.outfitSwap ? COMPACT_OUTFIT_SWAP : "",
  ]
    .filter((block) => block !== "")
    .join("\n\n");
  const dynamic = [
    ctx.savedCharacters ?? "",
    stitchBlock,
    ctx.ragContext ?? "",
    liveBlock,
    sourceFidelity(ctx.existing, ctx.references.length > 0, !!ctx.inSession, hasLivePrompt),
    sessionDirective(ctx.inSession, ctx.existing !== null, hasLivePrompt),
    ctx.recipes ?? "",
    naiKeptArtistsDirective(ctx.keptArtists),
    referenceDirective(ctx.references),
    naiLanguageDirective(ctx.language),
    outputBlock,
  ]
    .filter((block) => block !== "")
    .join("\n\n");
  return { cached, dynamic };
}

/** The system turn for one rewrite. */
export function naiRewriteSystemPrompt(ctx: NaiPromptContext): string {
  const { cached, dynamic } = naiRewriteSystemPromptParts(ctx);
  return [cached, dynamic].filter((block) => block !== "").join("\n\n");
}

/**
 * The attached images, named in the order they are sent.
 *
 * The order is the whole mechanism. Images go over the wire as an ordered list
 * with no captions of their own, so this line is what ties "image 2" in the
 * user's instruction to the second thing the model is looking at. A label, when
 * the user gave one, rides along so they can write "the outfit" instead of
 * counting.
 */
function referenceManifest(references: string[]): string {
  if (references.length === 0) return "";
  const listed = references
    .map((label, i) => {
      const name = label.trim();
      return name ? `image ${i + 1} (${name})` : `image ${i + 1}`;
    })
    .join(", ");
  const n = references.length;
  return `

${n} reference image${n === 1 ? "" : "s"} attached, in this order: ${listed}.`;
}

/**
 * What the instruction says when the user attached images and typed nothing.
 *
 * An image with no words is not an empty request, it is the most literal one
 * there is. The surrounding turn already tells the model the images are its
 * input, so the only thing missing is a verb.
 *
 * This lives here rather than as a pre-filled textarea because a placeholder
 * the user has to delete is worse than one they can ignore, and because only
 * this layer knows whether any images were attached at all.
 */
const IMPLIED_INSTRUCTION = "Do this.";

function instruction(prompt: string, references: string[]): string {
  const text = prompt.trim();
  if (text) return text;
  return references.length > 0 ? IMPLIED_INSTRUCTION : text;
}

function variantLabel(variant: NaiVariant): string {
  return variant === "full" ? "Full" : "Curated";
}

/** The user turn: the raw prompt plus what the model needs to know about the scene. */
export function naiUserPrompt(prompt: string, ctx: NaiPromptContext): string {
  const json = !!ctx.structuredJson;
  if (ctx.existing) return naiEditUserPrompt(prompt, ctx.existing, ctx.references, json);
  const hasLivePrompt = livePromptContextBlock(ctx.livePrompt, false) !== "";
  if (ctx.inSession) return naiSessionUserPrompt(prompt, ctx.references, json, hasLivePrompt);

  const boxes =
    ctx.characterCount > 0 && !hasLivePrompt
      ? json
        ? `\n\nThe user has ${ctx.characterCount} character box${
            ctx.characterCount === 1 ? "" : "es"
          } open, whose contents you have not been given, and their boxes will be resized to match your answer. Return one entry in "characters" per character the idea above actually calls for, and no more. Returning fewer entries than they have boxes is correct whenever the idea is smaller than what they had; never pad the array with a character the idea does not name.`
        : `\n\nThe user has ${ctx.characterCount} character box${
            ctx.characterCount === 1 ? "" : "es"
          } open, whose contents you have not been given, and their boxes will be resized to match your answer. Write one CHAR block per character the idea above actually calls for, and no more. Returning fewer blocks than they have boxes is correct whenever the idea is smaller than what they had; never pad the count with a character the idea does not name.`
      : "";
  const refs = referenceManifest(ctx.references);
  const inputs = hasLivePrompt
    ? "Use the message below (and the live prompt boxes in context if the message refers to or edits them; otherwise write a fresh prompt from the message alone)"
    : ctx.references.length
      ? "This text and the attached images are your only input, so build the whole prompt from them and invent nothing beyond them"
      : "This text is your only input, so build the whole prompt from it and invent nothing beyond it";
  return `Rewrite this into a V5 ${variantLabel(ctx.variant)} prompt. Hybrid tags plus natural language. Custom undesired content only. No quality or aesthetic filler. ${inputs}:

${instruction(prompt, ctx.references)}${refs}${boxes}`;
}

/**
 * The user turn for a session follow-up with no pasted prompt: a revision of the
 * newest answer, not a fresh rewrite. The blind turn's "this text is your only
 * input" is what made a follow-up drop everything earlier turns had added.
 */
function naiSessionUserPrompt(
  prompt: string,
  references: string[],
  structuredJson = false,
  hasLivePrompt = false,
): string {
  const target = hasLivePrompt
    ? "your newest answer in this session (or LIVE PROMPT BOXES if the message asks about or edits what is currently in the editor)"
    : "your newest answer in this session";
  const shape = structuredJson
    ? `Revise ${target} with the instruction below, and return the whole prompt again in the JSON output format: "base_tags", "base_prose", "uc", and one object in "characters" for each character still in the scene.`
    : `Revise ${target} with the instruction below, and return the whole prompt again in the output format: BASE and UC always, then one CHAR block for each character still in the scene.`;
  return `${shape} Keep every detail from earlier turns that this instruction does not change or contradict, including expression, pose and outfit, even where it does not mention them. If it clearly asks for a different image altogether, write that instead. Hybrid tags plus natural language. Custom undesired content only. No quality or aesthetic filler.

${instruction(prompt, references)}${referenceManifest(references)}`;
}

/**
 * The user turn when the current prompt came along with the instruction.
 *
 * Laid out in the same labelled shape the answer has to come back in, so that
 * "return every field" is a shape the model has already seen once rather than a
 * rule it has to reconstruct. Empty fields are marked rather than omitted: a
 * missing UC label reads as an instruction to leave undesired content alone,
 * where an empty one correctly reads as room to fill.
 */
function naiEditUserPrompt(
  prompt: string,
  existing: NaiExistingPrompt,
  references: string[],
  structuredJson = false,
): string {
  const mark = (text: string) => text.trim() || "(empty)";
  const boxes = existing.characters
    .map((box, i) => {
      const uc = existing.characterUcs?.[i]?.trim();
      return `CHAR ${i + 1}:\n${mark(box)}${uc ? `\n\nCHAR ${i + 1} UC:\n${uc}` : ""}`;
    })
    .join("\n\n");
  const applyLine = structuredJson
    ? `Apply this instruction to it, and return the whole prompt again in the JSON output format: "base_tags", "base_prose", and "uc" always, changed or not, plus one entry in "characters" for each character still in the scene (with its "uc" when it has one). A character the instruction takes out is removed by omitting its entry from "characters", not by blanking it. Never echo "(empty)" or write placeholders like "none" or "N/A" in any output field; leave empty fields as "". Hybrid tags plus natural language. Custom undesired content only. No quality or aesthetic filler.`
    : `Apply this instruction to it, and return the whole prompt again in the output format: BASE and UC always, changed or not, then one CHAR block for each character still in the scene, each followed by its CHAR n UC line when it has one. A character the instruction takes out is removed by leaving its block out, not by blanking it. Never echo "(empty)" or write placeholders like "none" or "N/A" in any field; leave empty fields blank. Hybrid tags plus natural language. Custom undesired content only. No quality or aesthetic filler.`;

  return `This is the user's prompt as it stands now.

BASE:
${mark(existing.base)}

UC:
${mark(existing.uc)}${boxes ? `\n\n${boxes}` : ""}

${applyLine}

${instruction(prompt, references)}${referenceManifest(references)}`;
}

/**
 * The comic page builder's panels, written by the same rules as the V5 rewrite.
 *
 * Each panel is generated as its own image and the app assembles the page, so
 * this replaces the rewrite's one-image-is-one-page comic advice, its character
 * boxes and its labelled output with one panel per entry in JSON. The cast's
 * looks, the page style and the setting are added to every panel by the app,
 * and the dialogue becomes the panel's Text: block, so the model writes neither.
 */
const COMIC_PANELS = `COMIC PANELS
This request is not the usual rewrite. You are writing the panels of one comic page, and each panel is generated as its own image. The app draws the borders and assembles the page.
- One panel is one image. Never write comic, multiple views, border, panel numbers or several panels into a panel's prompt.
- There are no character boxes here. Counts, who is in the panel and where they stand go in the panel's own prompt, in its tag line and its prose.
- The app adds the cast's appearance tags, the page style and the page setting to every panel. Do not repeat them. Name the cast by name in the prose so it is clear who does what.
- A panel prompt is a tag line (count, complexity, shot and framing, pose, action, expression, key objects, background), a blank line, then a short natural language body: camera, who stands where, the action, the light and the mood. Keep it to what this one panel shows.
- Dialogue goes in the panel's dialogue list, never in the prompt and never as a Text: block: the app letters it. One string per speech bubble, only the words, exactly as lettered, no speaker names and no quotation marks. At most two short bubbles per panel; panels are small.
- In the prose, name the speaker of each line and quote the line there, word for word, so the bubble lands on the right person. Add speech bubble and the text tag for its language to the tag line when there is dialogue.
- Keep the story beats in order and keep each panel's beat. Do not invent beats, characters or places the page does not have.
- Budget per panel: well under a third of the variant's prompt budget, and the dialogue short enough to letter in a small panel.

OUTPUT FORMAT
Reply with JSON only, no markdown fences and no commentary:
{"panels":[{"panel":<number>,"prompt":"<tag line>\\n\\n<natural language body>","dialogue":["<bubble>", "..."]}]}
Use an empty dialogue list for a silent panel. Write a panel only when it has a beat or a prompt to work from.`;

export interface NaiComicContext {
  variant: NaiVariant;
  rating?: ContentRating;
  language: NaiLanguage;
}

/** The system turn for writing a comic page's panels for V5. */
export function naiComicSystemPrompt(ctx: NaiComicContext): string {
  return [
    SHARED_RULES,
    naiVocabularyBlock(ctx.rating ?? "sfw"),
    SHARED_RULES_TAIL,
    `MODEL: V5 ${variantLabel(ctx.variant)}`,
    naiLanguageDirective(ctx.language),
    COMIC_PANELS,
  ].join("\n\n");
}
