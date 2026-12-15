-- Separate SQLite file. No prompt text or provider credentials are stored.
CREATE TABLE IF NOT EXISTS llm_spend (
    id TEXT PRIMARY KEY,
    workspace TEXT NOT NULL, project TEXT NOT NULL, task TEXT NOT NULL, run TEXT NOT NULL,
    day TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    model TEXT NOT NULL, price_version TEXT NOT NULL,
    input_rate INTEGER NOT NULL CHECK (input_rate > 0),
    output_rate INTEGER NOT NULL CHECK (output_rate > 0),
    estimated_input INTEGER NOT NULL CHECK (estimated_input >= 0),
    max_output INTEGER NOT NULL CHECK (max_output >= 0),
    reserved INTEGER NOT NULL CHECK (reserved > 0),
    actual_input INTEGER CHECK (actual_input >= 0), actual_output INTEGER CHECK (actual_output >= 0),
    actual INTEGER CHECK (actual >= 0), settled_at TEXT,
    CHECK ((actual IS NULL) = (actual_input IS NULL)
       AND (actual IS NULL) = (actual_output IS NULL)
       AND (actual IS NULL) = (settled_at IS NULL))
) STRICT;
CREATE INDEX IF NOT EXISTS llm_spend_task ON llm_spend(workspace, project, task);
CREATE INDEX IF NOT EXISTS llm_spend_day ON llm_spend(workspace, project, day);
CREATE INDEX IF NOT EXISTS llm_spend_month ON llm_spend(workspace, day);
CREATE INDEX IF NOT EXISTS llm_spend_pending ON llm_spend(workspace, project, created_at, id)
    WHERE actual IS NULL;
