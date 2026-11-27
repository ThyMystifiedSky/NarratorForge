import { config } from "zod";

// Zod otherwise probes `new Function`, which the server's Content-Security-Policy blocks.
// This module must be imported before any schema is created.
config({ jitless: true });
