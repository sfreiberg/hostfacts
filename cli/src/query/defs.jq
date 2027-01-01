# Filters jq has that the library leaves out, and two it has that are done
# here as jq does them.

# Takes away what's at each path. What's left of an object stays in the order
# it was in, which the library's own way of taking something away doesn't keep.
def delpaths($paths):
  def without($path):
    $path[0] as $first
    | if $path == [] then null
      elif . == null then .
      elif $path | length > 1 then
        if .[$first] == null then . else .[$first] |= without($path[1:]) end
      elif type == "object" then with_entries(select(.key != $first))
      else .[$first] |= empty
      end;
  # From the last to the first, so taking one away doesn't move the next.
  reduce ($paths | sort | reverse)[] as $path (.; without($path));
def del(paths): delpaths([path(paths)]);

def toarray: if type == "array" then . else [.] end;
def trimstr($end): ltrimstr($end) | rtrimstr($end);
def ascii: [.] | implode;

def IN(stream): any(stream == .; .);
def IN(source; stream): any(source == stream; .);
def INDEX(stream; name): reduce stream as $row ({}; .[$row | name | tostring] |= $row);
def INDEX(name): INDEX(.[]; name);

# Each scalar with the path to it, and the end of each object and list.
def tostream:
  def events($at):
    if (type == "object" or type == "array") and length > 0 then
      (if type == "object" then keys_unsorted else [range(length)] end) as $names
      | ($names[] as $name | .[$name] | events($at + [$name])),
        [$at + [$names[-1]]]
    else [$at, .]
    end;
  events([]);

# A row of a table. Only text, numbers, truth and nothing can be in one.
def row(text; between):
  if type != "array" then error("\(type) can't be a row, and only a list can") end
  | map(
      if type == "string" then text
      elif type == "null" then ""
      elif type == "array" or type == "object" then error("\(type) can't be in a row")
      else tostring
      end)
  | join(between);
def @csv: row("\"" + gsub("\""; "\"\"") + "\""; ",");
def @tsv: row(gsub("\\\\"; "\\\\") | gsub("\t"; "\\t") | gsub("\n"; "\\n") | gsub("\r"; "\\r"); "\t");
