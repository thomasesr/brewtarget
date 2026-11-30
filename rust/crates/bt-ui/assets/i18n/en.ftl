# The interface, in English.
#
# This is the source catalogue: every message starts here and the translated catalogues are
# written against it.  Keys are named for where the message is shown, not for what it says,
# so that rewording a label does not rename its key and lose every translation of it.
#
# Fluent syntax: https://projectfluent.org/fluent/guide/

## Options — the language selector

options-language = Language
options-language-system = Same as this device
options-language-untranslated = { $name } — not translated yet

## Words that mean the same wherever they are shown

common-up = Up
common-down = Down
common-remove = Remove
common-keep = Keep
common-delete = Delete
common-print = Print
common-name = Name
common-no = No

## The Brewday tab — the sheet you brew from

brewday-boil-volume = Boil Volume
brewday-post-boil-volume = Post-Boil Volume
brewday-into-fermenter = Into Fermenter
brewday-boil-time = Boil Time
brewday-grain = Grain
brewday-wort-from-mash = Wort From Mash
brewday-steps = Steps
brewday-nothing-to-do = There is nothing to do: this recipe has no mash, boil or fermentation.
brewday-generate = Generate Instructions
brewday-generate-short = Generate
brewday-overwrite =
    Generating instructions will overwrite the existing ones.  This is not undoable.  Proceed?
brewday-new-step = New step
brewday-new-step-label = Name of the step to insert
brewday-at = At
brewday-at-label = Where to insert the step
brewday-insert = Insert step
brewday-remove-step = Remove this step?

## The recipe screen

recipe-tab-recipe = Recipe
recipe-tab-extras = Extras
recipe-tab-water = Water
recipe-tab-brewday = Brewday
recipe-tab-brewlog = Brew Log
recipe-tab-versions = Versions
recipe-tab-fermentables = Fermentables
recipe-tab-hops = Hops
recipe-tab-miscs = Miscellaneous
recipe-tab-yeasts = Yeast
recipe-tab-mash = Mash
recipe-tab-boil = Boil
recipe-tab-fermentation = Fermentation
recipe-edit = Edit recipe
recipe-scale = Scale recipe
recipe-correct-og = Correct OG
recipe-lock = Lock
recipe-unlock = Unlock
recipe-locked = This recipe is locked
recipe-locked-why =
    A locked recipe has been brewed and is being kept as a record, so what it was brewed to
    cannot be changed.  Unlock it on the recipe to edit it.
recipe-duplicate = Duplicate
recipe-duplicating = Duplicating…
recipe-delete-confirm = Delete this recipe?
recipe-delete-yes = Yes, delete
recipe-saving = Saving…
recipe-style = Style
recipe-equipment = Equipment
recipe-batch-target = Batch Size — Target
recipe-batch-calculated = Batch Size — Calculated
recipe-packaged = Packaged
recipe-efficiency = Efficiency
recipe-boil-sg = Boil SG
recipe-brewer = Brewer
recipe-pre-boil-volume = Pre-Boil Volume
recipe-boil-time = Boil Time
recipe-locked-short = Locked

## Field labels, by the screen that shows them

brewlog-abv = ABV
brewlog-batch-name = Batch name
brewlog-brew-date = Brew date
brewlog-brewhouse-efficiency = Brewhouse efficiency
brewlog-efficiency-into-boil-kettle = Efficiency into boil kettle
brewlog-ferment-date = Ferment date
brewlog-forecast-og = Forecast OG
brewlog-measured-attenuation = Measured attenuation
brewlog-measured-final-gravity = Measured final gravity
brewlog-measured-final-volume-l = Measured final volume (L)
brewlog-measured-mash-final-temp-c = Measured mash final temp (°C)
brewlog-measured-original-gravity = Measured original gravity
brewlog-measured-pitch-temp-c = Measured pitch temp (°C)
brewlog-measured-post-boil-volume-l = Measured post-boil volume (L)
brewlog-measured-pre-boil-gravity = Measured pre-boil gravity
brewlog-measured-pre-boil-volume-l = Measured pre-boil volume (L)
brewlog-measured-strike-temp-c = Measured strike temp (°C)
brewlog-measured-volume-into-fermenter-l = Measured volume into fermenter (L)
brewlog-projected-abv = Projected ABV
classic-about-brewtarget = About Brewtarget
classic-copy-text = Copy text
classic-import-export = Import / Export
classic-inventory = Inventory
classic-new-recipe = New recipe
classic-options = Options
classic-redo = Redo
classic-timers = Timers
classic-undo = Undo
context-export = Export
context-new = New
context-snapshots = Snapshots
extras-assistant-brewer = Assistant Brewer
extras-bottle-keg-age-days = Bottle/Keg Age (days)
extras-bottle-keg-temp = Bottle/Keg Temp
extras-calories-12oz = Calories/12oz
extras-calories-33cl = Calories/33cl
extras-carbonation-volumes = Carbonation Volumes
extras-date-created = Date Created
extras-expected-wort-clarity = Expected wort clarity
extras-final-beer-ph = Final beer pH
extras-notes = Notes
extras-taste-notes = Taste Notes
extras-taste-rating = Taste Rating
extras-total-apparent-attenuation = Total apparent attenuation
options-color = Color
options-deleting-a-recipe-also-deletes-its-snapshots = Deleting a recipe also deletes its snapshots
options-enable-automatic-snapshots = Enable Automatic Snapshots
options-first-wort = First Wort (%)
options-ibu = IBU
options-mash-hop = Mash Hop (%)
options-mode = Mode
options-show-snapshots-by-default = Show snapshots by default
options-theme = Theme
print-batch-size = Batch Size
recipe-editor-batch-size-l = Batch size (L)
recipe-editor-boil-time-min = Boil time (min)
recipe-editor-efficiency = Efficiency (%)
recipe-editor-pre-boil-size-l = Pre-boil size (L)
recipes-search-recipes = Search recipes
rulers-bitterness-ibu = Bitterness (IBU)
rulers-fg = FG
rulers-ibu-gu = IBU/GU
rulers-og = OG
stock-amount-ordered = Amount ordered
stock-amount-received = Amount received
stock-amount-used = Amount used
stock-best-before = Best before
stock-comment = Comment
stock-date = Date
stock-date-ordered = Date ordered
stock-date-received = Date received
stock-note = Note
stock-supplier = Supplier
tools-abw = ABW
tools-actual-mash-temperature = Actual Mash Temperature
tools-actual-sg = Actual SG
tools-already-dissolved = Already Dissolved
tools-at-temperature = At Temperature
tools-beer-temperature = Beer Temperature
tools-calibrated-at = Calibrated At
tools-cells-required = Cells Required
tools-collected-beer-volume = Collected Beer Volume
tools-corrected-fg = Corrected FG
tools-corrected-og = Corrected OG
tools-current-plato = Current Plato
tools-desired-volumes = Desired Volumes
tools-dry-yeast = Dry Yeast
tools-fg-temperature = FG Temperature
tools-final-gravity-fg = Final Gravity (FG)
tools-grain-weight = Grain Weight
tools-hydrometer-calibration = Hydrometer Calibration
tools-infusion-water-temperature = Infusion Water Temperature
tools-measured-gravity = Measured Gravity
tools-og-20-c = OG (20 °C)
tools-og-temperature = OG Temperature
tools-original-grain-temperature = Original Grain Temperature
tools-original-gravity = Original Gravity
tools-original-gravity-og = Original Gravity (OG)
tools-original-plato = Original Plato
tools-pitch-rate = Pitch Rate
tools-real-extract = Real Extract
tools-refractive-index = Refractive Index
tools-result = Result
tools-sg-20-c = SG (20 °C)
tools-strike-water-temperature = Strike Water Temperature
tools-sugar-needed = Sugar Needed
tools-target-mash-temperature = Target Mash Temperature
tools-total-volume-of-water = Total Volume of Water
tools-value = Value
tools-vials-smack-packs = Vials / Smack Packs
tools-volume-to-add = Volume to Add
tools-water-to-grain = Water to Grain
tools-wort-volume = Wort Volume
tools-yeast-viability = Yeast Viability
water-adjust-acid-for-mash-ph-of = Adjust acid for mash pH of
water-base-profile = Base Profile
water-ca = Ca
water-cl = Cl
water-hco3 = HCO₃
water-keep-water-agents-in-sync = Keep water agents in sync
water-mg = Mg
water-na = Na
water-ph = pH
water-ro-in-mash = % RO in Mash
water-ro-in-sparge = % RO in Sparge
water-so4 = SO₄
water-target-profile = Target Profile

## The things a recipe is made of, and the catalogues that hold them

kind-fermentables = Fermentables
kind-hops = Hops
kind-miscs = Miscellaneous
kind-miscs-short = Miscs
kind-yeasts = Yeasts
kind-waters = Water
kind-styles = Styles
kind-equipments = Equipment
kind-mashes = Mash Profiles
kind-boils = Boil Profiles
kind-fermentations = Fermentation Profiles
kind-fermentable = Fermentable
kind-hop = Hop
kind-misc = Miscellaneous Ingredient
kind-yeast = Yeast
kind-water = Water
kind-style = Style
kind-equipment = Equipment
kind-mash = Mash Profile
kind-boil = Boil Profile
kind-fermentation = Fermentation Profile

## The navigation down the side

nav-menu = Menu
nav-brewtarget = Brewtarget
nav-sections = Sections
nav-recipes = Recipes
nav-ingredients = Ingredients
nav-inventory = Inventory
nav-tools = Tools
nav-timers = Timers
nav-transfer = Import / Export
nav-transfer-short = Transfer
nav-options = Options
nav-main = Main
context-recipe = Recipe
classic-menu-file = File
classic-menu-edit = Edit
classic-menu-view = View
classic-menu-tools = Tools
classic-menu-about = About
table-search = Search { $what }
