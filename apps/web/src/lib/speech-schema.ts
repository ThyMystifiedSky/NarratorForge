import { z } from "zod";

// Limits mirror `crates/core/src/speech.rs`; the server remains the authority.
export const speechSchema = z.object({
  /** Empty means the server's default. */
  provider: z.string(),
  /** `run:step` of a trained voice; empty means the base model. */
  voice: z.string(),
  text: z.string().trim().min(1, "Enter some text.").max(2000, "At most 2000 characters."),
  voice_description: z
    .string()
    .trim()
    .max(200, "At most 200 characters.")
    .regex(/^[^()]*$/, "Parentheses are not allowed here."),
  seed: z
    .string()
    .trim()
    .regex(/^\d*$/, "Whole numbers only.")
    .refine((v) => v === "" || Number(v) <= 0xffffffff, "Too large."),
});

export type SpeechForm = z.infer<typeof speechSchema>;
