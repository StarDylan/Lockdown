-- Levels are numbered 1 (Info) to 5 (Emergency) instead of 0 to 4 (D52).
-- Grafana rules use the severity names, so only stored numbers move.
UPDATE alarms SET level = level + 1, original_level = original_level + 1;
UPDATE deliveries SET level = level + 1;
UPDATE route_settings
SET raises_json = (SELECT json_group_object(key, value + 1) FROM json_each(route_settings.raises_json))
WHERE raises_json IS NOT NULL AND json_valid(raises_json) AND raises_json != '{}';
