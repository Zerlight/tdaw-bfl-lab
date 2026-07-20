ALTER TABLE experiments
ADD COLUMN failure_diagnostic TEXT;

ALTER TABLE experiments
ADD CONSTRAINT experiments_failure_diagnostic_bounded CHECK (
    failure_diagnostic IS NULL
    OR (
        status = 'failed'
        AND failure_diagnostic <> ''
        AND char_length(failure_diagnostic) <= 4096
    )
);
