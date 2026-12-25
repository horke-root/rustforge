-- Удобная оболочка вокруг действий движка. Всё, что здесь, доступно каждому скрипту.
local call, get_pos, set_pos = __api.call, __api.pos, __api.set_pos
__api = nil

local V = {}
V.__index = V
function vec(x, y, z) return setmetatable({ x or 0, y or 0, z or 0 }, V) end
local function v(a) return type(a) == "number" and vec(a, a, a) or a end
V.__add = function(a, b) a, b = v(a), v(b) return vec(a[1] + b[1], a[2] + b[2], a[3] + b[3]) end
V.__sub = function(a, b) a, b = v(a), v(b) return vec(a[1] - b[1], a[2] - b[2], a[3] - b[3]) end
V.__mul = function(a, b) a, b = v(a), v(b) return vec(a[1] * b[1], a[2] * b[2], a[3] * b[3]) end
V.__div = function(a, b) a, b = v(a), v(b) return vec(a[1] / b[1], a[2] / b[2], a[3] / b[3]) end
V.__unm = function(a) return vec(-a[1], -a[2], -a[3]) end
V.__eq = function(a, b) return a[1] == b[1] and a[2] == b[2] and a[3] == b[3] end
V.__tostring = function(a) return string.format("(%.2f, %.2f, %.2f)", a[1], a[2], a[3]) end
local axis = { x = 1, y = 2, z = 3 }
V.__index = function(t, k) local i = axis[k] if i then return rawget(t, i) end return V[k] end
V.__newindex = function(t, k, x) rawset(t, axis[k] or k, x) end
function V.dot(a, b) return a[1] * b[1] + a[2] * b[2] + a[3] * b[3] end
function V.cross(a, b) return vec(a[2] * b[3] - a[3] * b[2], a[3] * b[1] - a[1] * b[3], a[1] * b[2] - a[2] * b[1]) end
function V.length(a) return math.sqrt(a:dot(a)) end
function V.normal(a) local n = a:length() return n > 0 and a / n or vec() end
function V.lerp(a, b, t) return a + (b - a) * t end
function V.distance(a, b) return (a - b):length() end

-- Сущность: e.pos, e.rot, e.vel читаются и пишутся; остальные действия вызываются как e:push(vec(0, 5, 0)).
local E = {}
local both = { rot = true, scale = true, vel = true, parent = true }
local read = { name = true, forward = true, world_pos = true, children = true, alive = true, grounded = true }
E.__index = function(t, k)
  local id = rawget(t, "id")
  if k == "pos" then return vec(get_pos(id)) end
  if k == "parent" then return entity(call(k, id)) end
  if k == "children" then local out = {} for i, c in ipairs(call(k, id)) do out[i] = entity(c) end return out end
  if both[k] or read[k] then return call(k, id) end
  return function(_, ...) return call(k, id, ...) end
end
E.__newindex = function(t, k, x)
  if k == "pos" then set_pos(t.id, x[1], x[2], x[3])
  elseif k == "parent" then call(k, t.id, x and x.id or false)
  elseif both[k] then call(k, t.id, x)
  else error("у сущности нельзя записать «" .. tostring(k) .. "»: своё храните в self", 2) end
end
E.__eq = function(a, b) return a.id == b.id end
E.__tostring = function(t) return "сущность " .. tostring(t.id) end
function entity(id) return id and setmetatable({ id = id }, E) or nil end

local function plain(x) if getmetatable(x) == E then return x.id end return x end
-- Действия, которым не нужна сущность: forge.key("jump"), forge.spawn("bullet.prefab.json", pos).
forge = setmetatable({}, { __index = function(_, k)
  return function(...)
    local a = table.pack(...)
    for i = 1, a.n do a[i] = plain(a[i]) end
    local r = call(k, table.unpack(a, 1, a.n))
    if k == "find" or k == "spawn" then return entity(r) end
    if k == "tagged" then for i, id in ipairs(r) do r[i] = entity(id) end end
    if k == "ray" and r then r.entity = entity(r.entity) end
    return r
  end
end })
function print(...) local a = table.pack(...) for i = 1, a.n do a[i] = tostring(a[i]) end call("log", table.concat(a, " ", 1, a.n)) end

function __make(class, id, own)
  local me = setmetatable({ id = id, entity = entity(id) }, { __index = class })
  -- Таблицы по умолчанию копируются: иначе они были бы общими для всех экземпляров.
  for k, x in pairs(class) do
    if type(x) == "table" and type(k) == "string" and k:sub(1, 2) ~= "__" then
      local c = setmetatable({}, getmetatable(x)) for a, b in pairs(x) do c[a] = b end me[k] = c
    end
  end
  for k, x in pairs(own or {}) do
    if type(x) == "table" and #x == 3 and type(x[1]) == "number" then x = vec(x[1], x[2], x[3]) end
    me[k] = x
  end
  return me
end
