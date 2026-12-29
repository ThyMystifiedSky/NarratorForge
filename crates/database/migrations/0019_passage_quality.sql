-- Explanation for the current take, including an optional earlier sample.
ALTER TABLE segments ADD COLUMN quality_issue TEXT;
CREATE INDEX prior_readings ON samples(recording_id, file_position, start_secs)
    WHERE included = 1 AND confidence >= 0.8;
