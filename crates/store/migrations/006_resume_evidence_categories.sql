-- Earlier importers classified every role and project bullet as an achievement.
-- Preserve evidence IDs, including references from drafts and applications.
UPDATE evidence
SET category = 'experience'
WHERE category = 'achievement' AND source LIKE 'resume:%' AND details LIKE 'Role: %';

UPDATE evidence
SET category = 'project'
WHERE category = 'achievement' AND source LIKE 'project:%' AND details LIKE 'Project: %';
