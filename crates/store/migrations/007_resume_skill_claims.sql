-- A technology listed in a profile does not establish a proficiency level.
UPDATE evidence
SET claim = 'Skill: ' || substr(claim, length('Proficient in ') + 1)
WHERE category = 'skill' AND source = 'profile' AND claim LIKE 'Proficient in %';
