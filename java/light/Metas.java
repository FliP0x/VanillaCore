package light;

import java.util.Map;
import org.bukkit.inventory.meta.*;

/** What the data of any item is in Paper: worn down, repaired and turned into a block, besides what its kind has. */
interface Metas extends ItemMeta, Damageable, Repairable, BlockDataMeta {
    Metas clone();
    static Class<? extends Metas> of(Class<?> c) { return ALL.getOrDefault(c, Metas.class); }
    interface ArmorMeta_ extends Metas, ArmorMeta { ArmorMeta_ clone(); }
    interface ArmorStandMeta_ extends Metas, com.destroystokyo.paper.inventory.meta.ArmorStandMeta { ArmorStandMeta_ clone(); }
    interface AxolotlBucketMeta_ extends Metas, AxolotlBucketMeta { AxolotlBucketMeta_ clone(); }
    interface BannerMeta_ extends Metas, BannerMeta { BannerMeta_ clone(); }
    interface BlockStateMeta_ extends Metas, BlockStateMeta { BlockStateMeta_ clone(); }
    interface BookMeta_ extends Metas, BookMeta { BookMeta_ clone(); }
    interface BundleMeta_ extends Metas, BundleMeta { BundleMeta_ clone(); }
    interface ColorableArmorMeta_ extends Metas, ColorableArmorMeta { ColorableArmorMeta_ clone(); }
    interface CompassMeta_ extends Metas, CompassMeta { CompassMeta_ clone(); }
    interface CrossbowMeta_ extends Metas, CrossbowMeta { CrossbowMeta_ clone(); }
    interface EnchantmentStorageMeta_ extends Metas, EnchantmentStorageMeta { EnchantmentStorageMeta_ clone(); }
    interface FireworkEffectMeta_ extends Metas, FireworkEffectMeta { FireworkEffectMeta_ clone(); }
    interface FireworkMeta_ extends Metas, FireworkMeta { FireworkMeta_ clone(); }
    interface KnowledgeBookMeta_ extends Metas, KnowledgeBookMeta { KnowledgeBookMeta_ clone(); }
    interface LeatherArmorMeta_ extends Metas, LeatherArmorMeta { LeatherArmorMeta_ clone(); }
    interface MapMeta_ extends Metas, MapMeta { MapMeta_ clone(); }
    interface MusicInstrumentMeta_ extends Metas, MusicInstrumentMeta { MusicInstrumentMeta_ clone(); }
    interface OminousBottleMeta_ extends Metas, OminousBottleMeta { OminousBottleMeta_ clone(); }
    interface PotionMeta_ extends Metas, PotionMeta { PotionMeta_ clone(); }
    interface ShieldMeta_ extends Metas, ShieldMeta { ShieldMeta_ clone(); }
    interface SkullMeta_ extends Metas, SkullMeta { SkullMeta_ clone(); }
    interface SpawnEggMeta_ extends Metas, SpawnEggMeta { SpawnEggMeta_ clone(); }
    interface SuspiciousStewMeta_ extends Metas, SuspiciousStewMeta { SuspiciousStewMeta_ clone(); }
    interface TropicalFishBucketMeta_ extends Metas, TropicalFishBucketMeta { TropicalFishBucketMeta_ clone(); }
    Map<Class<?>, Class<? extends Metas>> ALL = Map.ofEntries(Map.entry(ArmorMeta.class, ArmorMeta_.class), Map.entry(com.destroystokyo.paper.inventory.meta.ArmorStandMeta.class, ArmorStandMeta_.class), Map.entry(AxolotlBucketMeta.class, AxolotlBucketMeta_.class), Map.entry(BannerMeta.class, BannerMeta_.class), Map.entry(BlockStateMeta.class, BlockStateMeta_.class), Map.entry(BookMeta.class, BookMeta_.class), Map.entry(BundleMeta.class, BundleMeta_.class), Map.entry(ColorableArmorMeta.class, ColorableArmorMeta_.class), Map.entry(CompassMeta.class, CompassMeta_.class), Map.entry(CrossbowMeta.class, CrossbowMeta_.class), Map.entry(EnchantmentStorageMeta.class, EnchantmentStorageMeta_.class), Map.entry(FireworkEffectMeta.class, FireworkEffectMeta_.class), Map.entry(FireworkMeta.class, FireworkMeta_.class), Map.entry(KnowledgeBookMeta.class, KnowledgeBookMeta_.class), Map.entry(LeatherArmorMeta.class, LeatherArmorMeta_.class), Map.entry(MapMeta.class, MapMeta_.class), Map.entry(MusicInstrumentMeta.class, MusicInstrumentMeta_.class), Map.entry(OminousBottleMeta.class, OminousBottleMeta_.class), Map.entry(PotionMeta.class, PotionMeta_.class), Map.entry(ShieldMeta.class, ShieldMeta_.class), Map.entry(SkullMeta.class, SkullMeta_.class), Map.entry(SpawnEggMeta.class, SpawnEggMeta_.class), Map.entry(SuspiciousStewMeta.class, SuspiciousStewMeta_.class), Map.entry(TropicalFishBucketMeta.class, TropicalFishBucketMeta_.class));
}
