-- Search that ignores accents, case and punctuation, and forgives a typo in a word.
CREATE EXTENSION IF NOT EXISTS fuzzystrmatch;

-- Plain words: "Sing‐Along (Dvořák)" becomes "sing along dvorak".
CREATE FUNCTION search_text(text) RETURNS text LANGUAGE sql STABLE AS $$
  SELECT btrim(regexp_replace(lower(unaccent($1)),
    '[\s!-/:-@\[-`{-~ -¿‐-⁞　-〿]+', ' ', 'g'))
$$;

-- Whether every word of the search is in the text: as written, as the start or middle of a word,
-- or within a letter or two of a word. Searches of fewer than four letters must be exact.
CREATE FUNCTION loosely(hay text, needle text) RETURNS boolean LANGUAGE sql STABLE AS $$
  SELECT coalesce(bool_and(
    h LIKE '%' || w || '%'
    OR (length(w) >= 4 AND (
      word_similarity(w, h) >= 0.6
      OR EXISTS (SELECT 1 FROM unnest(string_to_array(h, ' ')) hw
                 WHERE abs(length(hw) - length(w)) <= 2
                   AND levenshtein_less_equal(w, hw, CASE WHEN length(w) >= 7 THEN 2 ELSE 1 END)
                       <= CASE WHEN length(w) >= 7 THEN 2 ELSE 1 END)))), true)
  FROM (SELECT search_text(coalesce(hay, '')) h) a,
       unnest(string_to_array(search_text(needle), ' ')) w
$$;

-- How well it matches: 0 for starting with the search, 1 for containing it, 2 for the rest.
CREATE FUNCTION match_rank(hay text, needle text) RETURNS integer LANGUAGE sql STABLE AS $$
  SELECT CASE WHEN search_text(coalesce(hay, '')) LIKE search_text(needle) || '%' THEN 0
              WHEN search_text(coalesce(hay, '')) LIKE '%' || search_text(needle) || '%' THEN 1
              ELSE 2 END
$$;
