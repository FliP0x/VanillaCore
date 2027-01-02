package light;

import java.lang.annotation.*;

/** Whose method this one of ours stands for. With `maybe` it may say `Light.NONE`, and theirs is done after all. */
@Retention(RetentionPolicy.CLASS) @Target(ElementType.METHOD)
@interface In { Class<?> value(); String name() default ""; boolean fixed() default false; boolean maybe() default false; }
